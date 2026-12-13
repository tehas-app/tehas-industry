//! The adapter listener over a loopback port, with the checked-in test
//! certificates of `tests/fixtures/adapter` (made by its `make.sh`) and an
//! in-process rustls client. No network beyond loopback, no account.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::BodyExt;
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
        origins: listed(),
        own_app: false,
    }
}

/// The origins of the listeners that answer not served: the host of
/// [`GOOD`], with the credential `adapter` needs.
fn listed() -> BTreeMap<String, bool> {
    BTreeMap::from([("api.example.com".to_owned(), true)])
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
                origins: listed(),
                own_app: false,
            },
        );
    }
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        pins,
        app: None,
        client: None,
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
    supplier_request_id: Option<String>,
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
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{got}");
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
        app: None,
        client: None,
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
        app: None,
        client: None,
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

/// The standard base64 of `bytes`, padded, as the secrets hold a key.
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn the_app_is_industrys_with_its_key_from_the_secrets() {
    let pem = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../github-client/tests/fixtures/test-app-key.pem"),
    )
    .unwrap();
    let b64 = base64(pem.as_bytes());
    let github = Some(settings::Github { app_id: 4242 });
    let with = |value: &str| {
        let value = value.to_owned();
        move |name: &str| (name == settings::GITHUB_APP_KEY).then(|| value.clone())
    };
    let app = app_of(github, with(&b64)).unwrap().unwrap();
    assert_eq!((app.id, app.pem), (4242, pem));
    assert_eq!(app_of(None, with(&b64)).unwrap(), None, "no [github]");
    assert_eq!(app_of(github, |_: &str| None).unwrap(), None, "no key");
    assert_eq!(app_of(github, with("  ")).unwrap(), None, "an empty key");
    let e = app_of(github, with("bm90IGEga2V5")).unwrap_err();
    assert!(e.starts_with("INDUSTRY_GITHUB_APP_KEY: "), "{e}");
    assert!(!e.contains("bm90IGEga2V5"), "the value said: {e}");
}

#[test]
fn the_signin_client_is_read_from_the_secrets_beside_the_app_key() {
    let github = Some(settings::Github { app_id: 4242 });
    let both = |name: &str| match name {
        settings::GITHUB_CLIENT_ID => Some("Iv1.id".to_owned()),
        settings::GITHUB_CLIENT_SECRET => Some("s3cret".to_owned()),
        _ => None,
    };
    assert!(client_of(github, both).unwrap().is_some());
    assert!(client_of(None, both).unwrap().is_none(), "no [github]");
    assert!(
        client_of(github, |_: &str| None).unwrap().is_none(),
        "neither"
    );
    for (missing, given, value) in [
        (
            settings::GITHUB_CLIENT_SECRET,
            settings::GITHUB_CLIENT_ID,
            "Iv1.id",
        ),
        (
            settings::GITHUB_CLIENT_ID,
            settings::GITHUB_CLIENT_SECRET,
            "s3cret",
        ),
    ] {
        let one = |name: &str| (name == given).then(|| value.to_owned());
        let e = client_of(github, one).unwrap_err();
        assert!(e.starts_with(&format!("{missing}: ")), "{e}");
        assert!(!e.contains(value), "the value said: {e}");
    }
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
    // A factory with no origins: refused at its destination.
    let (resp, line) = answer(&acme(), &Minter::new(None, "api.test"), &req, false, now)
        .done()
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(resp.headers()[UPSTREAM_ERROR], "destination");
    assert_eq!(
        line,
        Line {
            time: "2026-12-08T12:00:00.000Z".into(),
            factory: "acme-web".into(),
            class: Some("none"),
            host: Some("api.example.com".into()),
            path: Some("/x".into()),
            request_id: Some("r-1".into()),
            supplier_request_id: None,
            status: 403,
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
    let (resp, line) = answer(&acme(), &Minter::new(None, "api.test"), &core, false, now)
        .done()
        .unwrap();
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
        supplier_request_id: None,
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
        app: None,
        client: None,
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

// The forwarding of `none` and `person` (#1773 part b), to a fake supplier
// on loopback whose certificate chains to the test CA of `make.sh`. The
// listener reaches it only through `Supplier::for_tests`, which the
// settings and the binary cannot reach.

/// What the fake supplier saw of one request.
#[derive(Debug, Clone)]
struct Got {
    method: String,
    target: String,
    headers: Vec<(String, Vec<u8>)>,
    body: Vec<u8>,
}

impl Got {
    fn header(&self, name: &str) -> Option<&[u8]> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_slice())
    }
}

/// How the fake supplier answers.
#[derive(Clone)]
enum Script {
    /// This status, these headers and this body.
    Answer(u16, Vec<(&'static str, String)>, Vec<u8>),
    /// A `200` after this long.
    Slow(Duration),
    /// The connection closed once the request came, with nothing answered.
    Close,
    /// The answer a function of the request gives, after the delay it
    /// names: the fake GitHub of the minting laws ([`mint_laws`]).
    Route(Arc<Routed>),
}

/// A routed answer: the status, headers, body and delay of a request.
type Routed = dyn Fn(&Got) -> (u16, Vec<(&'static str, String)>, Vec<u8>, Duration) + Send + Sync;

fn ok_json() -> Script {
    Script::Answer(
        200,
        vec![
            ("content-type", "application/json".into()),
            ("x-github-request-id", "ABCD:1234:5678".into()),
        ],
        b"{\"items\":[1,2]}".to_vec(),
    )
}

/// A fake supplier on loopback with certificate `cert` (`supplier` or
/// `supplier-rogue`), and what it saw.
struct Fake {
    addr: SocketAddr,
    got: Arc<Mutex<Vec<Got>>>,
}

async fn fake(cert: &str, script: Script) -> Fake {
    let chain = vec![CertificateDer::from_pem_file(fixture(&format!("{cert}.pem"))).unwrap()];
    let key = PrivateKeyDer::from_pem_file(fixture(&format!("{cert}.key"))).unwrap();
    let mut config =
        rustls::ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .unwrap();
    config.alpn_protocols = vec![ALPN_H1.to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let got = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&got);
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let (acceptor, seen, script) = (acceptor.clone(), Arc::clone(&seen), script.clone());
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                if let Script::Close = script {
                    let mut buf = [0u8; 1024];
                    let _ = tls.read(&mut buf).await;
                    seen.lock().unwrap().push(Got {
                        method: String::new(),
                        target: String::new(),
                        headers: Vec::new(),
                        body: Vec::new(),
                    });
                    return;
                }
                let service = service_fn(move |req: Request<hyper::body::Incoming>| {
                    let (seen, script) = (Arc::clone(&seen), script.clone());
                    async move {
                        let (head, body) = req.into_parts();
                        let body = body.collect().await.unwrap().to_bytes().to_vec();
                        let got = Got {
                            method: head.method.to_string(),
                            target: head.uri.to_string(),
                            headers: head
                                .headers
                                .iter()
                                .map(|(n, v)| (n.as_str().to_owned(), v.as_bytes().to_vec()))
                                .collect(),
                            body,
                        };
                        seen.lock().unwrap().push(got.clone());
                        let (status, headers, body) = match script {
                            Script::Answer(s, h, b) => (s, h, b),
                            Script::Slow(d) => {
                                tokio::time::sleep(d).await;
                                (200, Vec::new(), b"late".to_vec())
                            }
                            Script::Route(route) => {
                                let (s, h, b, d) = route(&got);
                                tokio::time::sleep(d).await;
                                (s, h, b)
                            }
                            Script::Close => unreachable!(),
                        };
                        let mut resp = Response::new(Full::new(Bytes::from(body)));
                        *resp.status_mut() = StatusCode::from_u16(status).unwrap();
                        for (n, v) in headers {
                            resp.headers_mut()
                                .append(n, HeaderValue::from_str(&v).unwrap());
                        }
                        Ok::<_, Infallible>(resp)
                    }
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(tls), service)
                    .await;
            });
        }
    });
    Fake { addr, got }
}

fn test_ca() -> Vec<CertificateDer<'static>> {
    vec![CertificateDer::from_pem_file(fixture("supplier-ca.pem")).unwrap()]
}

/// A resolver that gives `addrs` for every name.
fn resolving_to(addrs: Vec<SocketAddr>) -> forward::Resolve {
    Arc::new(move |_host: &str| {
        let addrs = addrs.clone();
        Box::pin(async move { Ok(addrs) })
    })
}

/// The caps of the forwarding tests: 64 KiB both ways.
const CAP: usize = 64 << 10;

/// The tests' supplier: every name resolves to the fake at `addr`, which
/// alone is let past the address checks.
fn supplier_at(addr: SocketAddr) -> Supplier {
    Supplier::for_tests(test_ca(), resolving_to(vec![addr]), Some(addr), (CAP, CAP))
}

/// The origins of the forwarding tests: `supplier.test` with the
/// credential, `files.supplier.test` without.
fn origins() -> Vec<(&'static str, bool)> {
    vec![("supplier.test", true), ("files.supplier.test", false)]
}

/// A listener whose factory acme-web (client a) holds `origins`, reaching
/// suppliers through `supplier`.
async fn start_forwarding(origins: &[(&str, bool)], supplier: Supplier) -> Running {
    let dir = testing::TestDir::new("gateway-adapter-forward");
    let mut pins = Pins::new();
    pins.insert(
        pin_of("a"),
        Bound {
            factory: "acme-web".into(),
            repo: "acme/web".into(),
            origins: origins.iter().map(|(h, c)| ((*h).to_owned(), *c)).collect(),
            own_app: false,
        },
    );
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        pins,
        app: None,
        client: None,
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier);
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

const FAR: &str = "2999-01-01T00:00:00Z";
const PERSON_TOKEN: &str = "Bearer person-token-7f3a";

/// A request of `class` for `target` (host, path and query) with `extra`
/// header lines and `body`, by deadline `deadline`.
fn request(
    method: &str,
    class: &str,
    target: &str,
    extra: &str,
    body: &str,
    deadline: &str,
) -> String {
    format!(
        "{method} /v1/{class}/{target} HTTP/1.1\r\nHost: localhost\r\n\
         Tehas-Request-Id: req-9\r\nTehas-Deadline: {deadline}\r\n\
         Tehas-Port-Method: issues.list\r\n{extra}Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn none_get(target: &str) -> String {
    request("GET", "none", target, "", "", FAR)
}

fn person_get(target: &str) -> String {
    request(
        "GET",
        "person",
        target,
        &format!("Authorization: {PERSON_TOKEN}\r\n"),
        "",
        FAR,
    )
}

async fn send_a(run: &Running, text: &str) -> String {
    send(
        run.addr,
        client(&[&version::TLS13], Some("a"), ALPN_H1),
        text,
    )
    .await
    .unwrap()
}

/// The status line's code of a raw answer.
fn status_of(raw: &str) -> u16 {
    raw.split(' ').nth(1).unwrap().parse().unwrap()
}

/// A header's value in a raw answer, its name in lower case.
fn header_of<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    let head = raw.split("\r\n\r\n").next().unwrap();
    head.lines().skip(1).find_map(|l| {
        let (n, v) = l.split_once(':')?;
        n.eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn body_of(raw: &str) -> &str {
    raw.split_once("\r\n\r\n").unwrap().1
}

#[tokio::test]
async fn a_none_request_reaches_its_supplier_and_its_answer_comes_back_as_it_came() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(
        &run,
        &none_get("files.supplier.test/items/o/r/issues?state=open&page=2"),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(
        header_of(&got, "x-github-request-id"),
        Some("ABCD:1234:5678")
    );
    assert_eq!(
        header_of(&got, UPSTREAM_ERROR),
        None,
        "the supplier's own answer"
    );
    assert_eq!(body_of(&got), "{\"items\":[1,2]}");
    let seen = sup.got.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "GET");
    assert_eq!(seen[0].target, "/items/o/r/issues?state=open&page=2");
    assert_eq!(seen[0].header("host"), Some(&b"files.supplier.test"[..]));
    assert_eq!(
        seen[0].header("authorization"),
        None,
        "none attaches nothing"
    );
    let lines = lines(&run.records, 1).await;
    let (l, _) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("none"));
    assert_eq!(l.host.as_deref(), Some("files.supplier.test"));
    assert_eq!(l.path.as_deref(), Some("/items/o/r/issues"), "no query");
    assert_eq!(l.request_id.as_deref(), Some("req-9"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("ABCD:1234:5678"));
    assert_eq!(l.status, 200);
}

#[tokio::test]
async fn an_empty_or_absent_list_refuses_every_none_and_person_request() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&[], supplier_at(sup.addr)).await;
    for text in [
        none_get("files.supplier.test/items"),
        person_get("supplier.test/items"),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 403, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("destination"));
    }
    let lines = lines(&run.records, 2).await;
    assert_eq!(
        lines
            .iter()
            .map(|(l, _)| (l.class.clone().unwrap(), l.status))
            .collect::<Vec<_>>(),
        [("none".to_owned(), 403), ("person".to_owned(), 403)],
        "each refusal recorded"
    );
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing reached the supplier"
    );
}

#[tokio::test]
async fn a_host_outside_the_list_or_of_the_other_flag_is_refused_in_both_classes() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    for text in [
        none_get("other.test/items"),
        person_get("other.test/items"),
        // none to an origin with the credential, person to one without.
        none_get("supplier.test/items"),
        person_get("files.supplier.test/items"),
        // A name under a listed one is not listed.
        none_get("a.files.supplier.test/items"),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 403, "{text}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("destination"));
    }
    lines(&run.records, 5).await;
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing reached the supplier"
    );
}

#[tokio::test]
async fn a_listed_name_that_resolves_to_a_refused_address_is_not_connected_to() {
    let sup = fake("supplier", ok_json()).await;
    // The fake's own address is exempt, and the name never resolves to it.
    // Loopback, RFC 1918, cloud metadata and IPv4-mapped loopback, built
    // from their numbers.
    let refused_addrs: Vec<SocketAddr> = [
        IpAddr::from(Ipv4Addr::new(127, 0, 0, 2)),
        IpAddr::from(Ipv4Addr::new(10, 0, 0, 1)),
        IpAddr::from(Ipv4Addr::new(169, 254, 169, 254)),
        IpAddr::from(Ipv4Addr::LOCALHOST.to_ipv6_mapped()),
    ]
    .into_iter()
    .map(|ip| SocketAddr::new(ip, 443))
    .collect();
    let supplier = Supplier::for_tests(
        test_ca(),
        resolving_to(refused_addrs),
        Some(sup.addr),
        (CAP, CAP),
    );
    let run = start_forwarding(&origins(), supplier).await;
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("address"));
    assert!(sup.got.lock().unwrap().is_empty());
}

#[test]
fn the_test_seam_exempts_one_loopback_address_and_nothing_else() {
    let at = SocketAddr::from((Ipv4Addr::new(10, 0, 0, 1), 443));
    let s = Supplier::for_tests(test_ca(), resolving_to(vec![]), Some(at), (CAP, CAP));
    assert!(!s.allowed(at), "a private address is never exempt");
    let at: SocketAddr = "127.0.0.1:4443".parse().unwrap();
    let s = Supplier::for_tests(test_ca(), resolving_to(vec![]), Some(at), (CAP, CAP));
    assert!(s.allowed(at));
    assert!(
        !s.allowed("127.0.0.1:4444".parse().unwrap()),
        "only the one address"
    );
}

#[tokio::test]
async fn a_supplier_certificate_that_does_not_chain_to_the_pinned_roots_is_refused() {
    let sup = fake("supplier-rogue", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("tls"));
    assert!(sup.got.lock().unwrap().is_empty(), "no request sent");
    // The binary's roots are the webpki set: the test CA is not among them.
    let sup = fake("supplier", ok_json()).await;
    let mut binary = Supplier::new().unwrap();
    binary.resolve = resolving_to(vec![sup.addr]);
    binary.exempt = vec![sup.addr];
    let run = start_forwarding(&origins(), binary).await;
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("tls"), "{got}");
    assert!(sup.got.lock().unwrap().is_empty(), "no request sent");
}

#[tokio::test]
async fn person_forwards_the_factorys_authorization_byte_for_byte_and_nothing_else() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let text = request(
        "POST",
        "person",
        "supplier.test/items/o/r/issues",
        &format!(
            "Authorization: {PERSON_TOKEN}\r\nTehas-Permissions: issues:write\r\n\
             Accept: application/json\r\nContent-Type: application/json\r\n\
             User-Agent: factory/2\r\nX-Github-Api-Version: 2022-11-28\r\n\
             Keep-Alive: timeout=5\r\nTE: trailers\r\nProxy-Authorization: Basic eA==\r\n\
             X-Forwarded-For: 192.0.2.1\r\nVia: 1.1 factory\r\n"
        ),
        "{\"title\":\"t\"}",
        FAR,
    );
    let got = send_a(&run, &text).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let seen = sup.got.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    let g = &seen[0];
    assert_eq!(g.method, "POST");
    assert_eq!(g.header("authorization"), Some(PERSON_TOKEN.as_bytes()));
    assert_eq!(g.header("tehas-request-id"), Some(&b"req-9"[..]), "as is");
    assert_eq!(g.body, b"{\"title\":\"t\"}");
    let mut names: Vec<&str> = g.headers.iter().map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "accept",
            "accept-encoding",
            "authorization",
            "content-length",
            "content-type",
            "host",
            "tehas-request-id",
            "user-agent",
            "x-github-api-version",
        ],
        "the deadline, the port method, the permissions and the hop by hop headers stay"
    );
    assert_eq!(g.header("accept-encoding"), Some(&b"gzip"[..]));
}

#[tokio::test]
async fn an_upgrade_or_h2c_request_is_refused_before_any_supplier() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let text = request(
        "GET",
        "none",
        "files.supplier.test/items",
        "Upgrade: h2c\r\nHTTP2-Settings: AAMAAABkAAQAAP__\r\n",
        "",
        FAR,
    );
    // hyper ends a connection that asked an upgrade without TLS's close
    // notice, so what came is read up to the end, however it ends.
    let mut tls = connect(run.addr).await;
    tls.write_all(text.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), tls.read_to_end(&mut out)).await;
    let got = String::from_utf8_lossy(&out);
    assert_eq!(status_of(&got), 400, "{got}");
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_answer_keeps_its_allowed_headers_and_the_record_its_supplier_id() {
    let sup = fake(
        "supplier",
        Script::Answer(
            200,
            vec![
                ("content-type", "application/json".into()),
                ("x-github-request-id", "EF01:77".into()),
                ("set-cookie", "session=s3cr3t".into()),
                ("www-authenticate", "Basic realm=\"x\"".into()),
                ("location", "https://elsewhere.test/".into()),
                ("x-ratelimit-remaining", "4999".into()),
                ("x-internal", "nope".into()),
            ],
            b"[]".to_vec(),
        ),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(&run, &person_get("supplier.test/items")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "x-github-request-id"), Some("EF01:77"));
    assert_eq!(header_of(&got, "x-ratelimit-remaining"), Some("4999"));
    for gone in ["set-cookie", "www-authenticate", "location", "x-internal"] {
        assert_eq!(header_of(&got, gone), None, "{gone}: {got}");
    }
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.request_id.as_deref(), Some("req-9"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("EF01:77"));
    for value in [
        "person-token",
        "Bearer",
        "s3cr3t",
        "issues.list",
        "2999",
        "[]",
    ] {
        assert!(!text.contains(value), "{value} recorded: {text}");
    }
}

#[tokio::test]
async fn a_3xx_comes_back_as_it_came_and_is_not_followed() {
    let sup = fake(
        "supplier",
        Script::Answer(
            302,
            vec![
                ("location", "https://files.supplier.test/elsewhere".into()),
                ("set-cookie", "a=b".into()),
            ],
            Vec::new(),
        ),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(&run, &none_get("files.supplier.test/items/o/r/tarball")).await;
    assert_eq!(status_of(&got), 302, "{got}");
    assert_eq!(
        header_of(&got, "location"),
        Some("https://files.supplier.test/elsewhere")
    );
    assert_eq!(header_of(&got, "set-cookie"), None);
    assert_eq!(sup.got.lock().unwrap().len(), 1, "exactly one request");
}

fn gz(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

#[tokio::test]
async fn a_gzip_answer_within_the_cap_comes_back_as_it_came() {
    let body = gz(b"{\"ok\":true}");
    let sup = fake(
        "supplier",
        Script::Answer(200, vec![("content-encoding", "gzip".into())], body.clone()),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("a"), ALPN_H1),
        &none_get("files.supplier.test/items"),
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-encoding"), Some("gzip"));
    assert_eq!(
        header_of(&got, "content-length"),
        Some(body.len().to_string().as_str())
    );
}

#[tokio::test]
async fn an_encoding_other_than_gzip_or_identity_and_a_gzip_bomb_are_refused() {
    for (script, word) in [
        (
            Script::Answer(200, vec![("content-encoding", "br".into())], b"x".to_vec()),
            "encoding",
        ),
        (
            Script::Answer(
                200,
                vec![("content-encoding", "deflate".into())],
                b"x".to_vec(),
            ),
            "encoding",
        ),
        (
            Script::Answer(
                200,
                vec![("content-encoding", "gzip".into())],
                b"not gzip".to_vec(),
            ),
            "encoding",
        ),
        // Small on the wire, past the cap once inflated.
        (
            Script::Answer(
                200,
                vec![("content-encoding", "gzip".into())],
                gz(&vec![0; CAP * 64]),
            ),
            "body-cap",
        ),
        // Past the cap as it came.
        (
            Script::Answer(200, Vec::new(), vec![b'x'; CAP + 1]),
            "body-cap",
        ),
    ] {
        let sup = fake("supplier", script).await;
        let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
        let got = send_a(&run, &none_get("files.supplier.test/items")).await;
        assert_eq!(status_of(&got), 502, "{word}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(word), "{got}");
    }
}

#[tokio::test]
async fn a_request_body_over_the_cap_is_refused_before_any_supplier() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let big = "x".repeat(CAP + 1);
    let got = send_a(
        &run,
        &request("POST", "none", "files.supplier.test/items", "", &big, FAR),
    )
    .await;
    assert_eq!(status_of(&got), 400, "{got}");
    // And one that inflates past it.
    let bomb = gz(&vec![b'a'; CAP * 4]);
    let text = format!(
        "POST /v1/none/files.supplier.test/items HTTP/1.1\r\nHost: localhost\r\n\
         Tehas-Request-Id: req-9\r\nTehas-Deadline: {FAR}\r\nContent-Encoding: gzip\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        bomb.len()
    );
    let mut tls = connect(run.addr).await;
    tls.write_all(text.as_bytes()).await.unwrap();
    tls.write_all(&bomb).await.unwrap();
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), tls.read_to_end(&mut out))
        .await
        .unwrap()
        .unwrap();
    let got = String::from_utf8_lossy(&out);
    assert_eq!(status_of(&got), 400, "{got}");
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_deadline_that_passes_mid_answer_cuts_the_supplier_call() {
    let sup = fake("supplier", Script::Slow(Duration::from_secs(30))).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let deadline =
        (Utc::now() + chrono::Duration::seconds(3)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let started = std::time::Instant::now();
    let got = send_a(
        &run,
        &request(
            "GET",
            "none",
            "files.supplier.test/items",
            "",
            "",
            &deadline,
        ),
    )
    .await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "cut at the deadline"
    );
    assert_eq!(sup.got.lock().unwrap().len(), 1, "it was sent, then cut");
    // A deadline with less than the least time left is not sent at all.
    let soon = (Utc::now() + chrono::Duration::milliseconds(900))
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    let got = send_a(
        &run,
        &request("GET", "none", "files.supplier.test/items", "", "", &soon),
    )
    .await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert_eq!(sup.got.lock().unwrap().len(), 1, "not sent");
}

#[tokio::test]
async fn a_supplier_that_refuses_or_closes_early_is_a_502_never_a_2xx() {
    // Nothing listens at `gone`: it is a port the law holds bound and
    // never listens on, so every connection to it is refused and no law
    // running beside this one can be handed the port while the request
    // is on its way. A port just freed is no such thing: the kernel
    // gives it to the next bind, and a neighbour's live supplier stood
    // there on the beta.2 gate's failed run and was answered as if it
    // were the refused one.
    let refused = tokio::net::TcpSocket::new_v4().unwrap();
    refused.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let gone = refused.local_addr().unwrap();
    let run = start_forwarding(&origins(), supplier_at(gone)).await;
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("connect"));
    let sup = fake("supplier", Script::Close).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("answer"));
}

#[tokio::test]
async fn a_person_line_holds_no_token_and_no_body_is_written_anywhere() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let text = request(
        "POST",
        "person",
        "supplier.test/items/o/r/issues?access=hidden-query",
        &format!("Authorization: {PERSON_TOKEN}\r\nContent-Type: application/json\r\n"),
        "{\"body\":\"request-body-marker\"}",
        FAR,
    );
    let got = send_a(&run, &text).await;
    assert_eq!(status_of(&got), 200, "{got}");
    lines(&run.records, 1).await;
    let dir = run.records.parent().unwrap();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        for value in [
            "person-token",
            "request-body-marker",
            "items\":[1,2]",
            "hidden-query",
            "application/json",
        ] {
            assert!(
                !text.contains(value),
                "{value} in {}: {text}",
                path.display()
            );
        }
    }
}

#[tokio::test]
async fn without_an_app_adapter_and_the_core_only_routes_answer_not_served() {
    // The listener of these tests has no App: `adapter` and `mint/cycle`
    // mint nothing, a sign-in of the spec's form waits for its exchange,
    // and fetch is not served yet.
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    for text in [
        request(
            "GET",
            "adapter",
            "supplier.test/items",
            "Tehas-Permissions: issues:read\r\n",
            "",
            FAR,
        ),
        format!(
            "POST /v1/mint/cycle HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: r\r\n\
             Tehas-Deadline: {FAR}\r\nTehas-Permissions: contents:write\r\nConnection: close\r\n\r\n"
        ),
        format!(
            "POST /v1/signin/exchange HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: r\r\n\
             Tehas-Deadline: {FAR}\r\nContent-Type: application/json\r\nContent-Length: 48\r\n\
             Connection: close\r\n\r\n{{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/\"}}"
        ),
        format!(
            "GET /v1/fetch/git:supplier.test/acme/web@{sha} HTTP/1.1\r\nHost: localhost\r\n\
             Tehas-Request-Id: r\r\nTehas-Deadline: {FAR}\r\nConnection: close\r\n\r\n"
        ),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    }
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_adapter_request_to_a_host_outside_the_list_is_refused_with_403() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    // Outside the list, and listed without the credential adapter needs.
    for host in ["other.test", "files.supplier.test"] {
        let text = request(
            "GET",
            "adapter",
            &format!("{host}/items"),
            "Tehas-Permissions: issues:read\r\n",
            "",
            FAR,
        );
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 403, "{host}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("destination"));
    }
    let lines = lines(&run.records, 2).await;
    for (l, _) in &lines {
        assert_eq!((l.class.as_deref(), l.status), (Some("adapter"), 403));
    }
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_head_answer_with_gzip_and_an_empty_body_comes_back_as_it_came() {
    let sup = fake(
        "supplier",
        Script::Answer(
            200,
            vec![
                ("content-encoding", "gzip".into()),
                ("etag", "\"e1\"".into()),
            ],
            Vec::new(),
        ),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(
        &run,
        &request("HEAD", "none", "files.supplier.test/items", "", "", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None, "{got}");
    assert_eq!(header_of(&got, "content-encoding"), Some("gzip"));
    assert_eq!(header_of(&got, "etag"), Some("\"e1\""));
    assert_eq!(sup.got.lock().unwrap()[0].method, "HEAD");
}

#[tokio::test]
async fn a_304_with_gzip_and_an_empty_body_comes_back_as_it_came() {
    let sup = fake(
        "supplier",
        Script::Answer(
            304,
            vec![
                ("content-encoding", "gzip".into()),
                ("etag", "\"e1\"".into()),
                ("x-github-request-id", "AB:304".into()),
            ],
            Vec::new(),
        ),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(
        &run,
        &request(
            "GET",
            "none",
            "files.supplier.test/items",
            "If-None-Match: \"e1\"\r\n",
            "",
            FAR,
        ),
    )
    .await;
    assert_eq!(status_of(&got), 304, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None, "{got}");
    assert_eq!(header_of(&got, "etag"), Some("\"e1\""));
    assert_eq!(
        sup.got.lock().unwrap()[0].header("if-none-match"),
        Some(&b"\"e1\""[..])
    );
    let lines = lines(&run.records, 1).await;
    assert_eq!(lines[0].0.status, 304);
    assert_eq!(lines[0].0.supplier_request_id.as_deref(), Some("AB:304"));
}

#[tokio::test]
async fn a_head_answer_keeps_the_suppliers_content_length() {
    let sup = fake(
        "supplier",
        Script::Answer(
            200,
            vec![
                ("content-type", "application/json".into()),
                ("content-length", "1234".into()),
            ],
            Vec::new(),
        ),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(
        &run,
        &request("HEAD", "none", "files.supplier.test/items", "", "", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-length"), Some("1234"), "{got}");
    assert_eq!(body_of(&got), "");
}

#[tokio::test]
async fn a_factory_that_closes_mid_call_still_leaves_its_one_line() {
    let sup = fake("supplier", Script::Slow(Duration::from_secs(30))).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let mut tls = connect(run.addr).await;
    tls.write_all(none_get("files.supplier.test/items").as_bytes())
        .await
        .unwrap();
    for _ in 0..250 {
        if !sup.got.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(sup.got.lock().unwrap().len(), 1, "the request was sent");
    // The factory goes before the answer comes.
    drop(tls);
    let lines = lines(&run.records, 1).await;
    let (l, _) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("none"));
    assert_eq!(l.host.as_deref(), Some("files.supplier.test"));
    assert_eq!(l.request_id.as_deref(), Some("req-9"));
    assert_eq!(l.status, 499, "the line says the factory closed");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let text = std::fs::read_to_string(&run.records).unwrap();
    assert_eq!(text.lines().count(), 1, "exactly one line: {text}");
}

#[tokio::test]
async fn an_address_that_never_answers_leaves_time_for_the_next() {
    let sup = fake("supplier", ok_json()).await;
    // A listener whose queue is full takes no new connection and refuses
    // none: the connection waits, as at an address that drops every packet.
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket
        .bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .unwrap();
    let hole = socket.listen(0).unwrap();
    let hole_addr = hole.local_addr().unwrap();
    let _filler = std::net::TcpStream::connect(hole_addr).unwrap();
    let mut supplier = Supplier::for_tests(
        test_ca(),
        resolving_to(vec![hole_addr, sup.addr]),
        Some(sup.addr),
        (CAP, CAP),
    );
    supplier.exempt.push(hole_addr);
    supplier.connect_max = Duration::from_millis(500);
    let run = start_forwarding(&origins(), supplier).await;
    let started = std::time::Instant::now();
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(sup.got.lock().unwrap().len(), 1);
}

/// A fake supplier on loopback with the `supplier` certificate that reads
/// each request's head and answers `raw` as it is, then closes: an answer
/// hyper's server would never write.
async fn raw_fake(raw: Vec<u8>) -> SocketAddr {
    let chain = vec![CertificateDer::from_pem_file(fixture("supplier.pem")).unwrap()];
    let key = PrivateKeyDer::from_pem_file(fixture("supplier.key")).unwrap();
    let mut config =
        rustls::ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .unwrap();
    config.alpn_protocols = vec![ALPN_H1.to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let (acceptor, raw) = (acceptor.clone(), raw.clone());
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let mut head = Vec::new();
                let mut buf = [0u8; 4096];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match tls.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = tls.write_all(&raw).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    addr
}

/// `body` in chunks of 4 KiB, with its last chunk.
fn chunked(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for c in body.chunks(4096) {
        out.extend_from_slice(format!("{:x}\r\n", c.len()).as_bytes());
        out.extend_from_slice(c);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"0\r\n\r\n");
    out
}

#[tokio::test]
async fn an_answer_with_a_transfer_coding_other_than_chunked_is_a_502() {
    // Small on the wire, 8 MiB of zeros once inflated, far past the cap.
    let bomb = gz(&vec![0; 8 << 20]);
    let head = |te: &str| {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: {te}\r\n\r\n"
        )
        .into_bytes()
    };
    for (te, body) in [
        ("gzip, chunked", chunked(&bomb)),
        ("GZIP , Chunked", chunked(&bomb)),
        ("deflate, chunked", chunked(b"x")),
        ("chunked, chunked", chunked(b"x")),
        ("gzip", bomb.clone()),
    ] {
        let mut raw = head(te);
        raw.extend_from_slice(&body);
        let run = start_forwarding(&origins(), supplier_at(raw_fake(raw).await)).await;
        let got = send_a(&run, &none_get("files.supplier.test/items")).await;
        assert_eq!(status_of(&got), 502, "{te}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("encoding"), "{te}");
        let lines = lines(&run.records, 1).await;
        assert_eq!(lines[0].0.status, 502, "{te}");
    }
    // Plain chunked is taken off whole, and the answer comes back.
    let mut raw = head("chunked");
    raw.extend_from_slice(&chunked(b"{\"items\":[1,2]}"));
    let run = start_forwarding(&origins(), supplier_at(raw_fake(raw).await)).await;
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(body_of(&got), "{\"items\":[1,2]}");
}

/// Send `head` then `body` as client a, and read what comes back.
async fn send_bytes(run: &Running, head: &str, body: &[u8]) -> String {
    let mut tls = connect(run.addr).await;
    tls.write_all(head.as_bytes()).await.unwrap();
    // The listener may answer and close before the body is all written.
    let _ = tls.write_all(body).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), tls.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn a_request_with_a_transfer_coding_other_than_chunked_is_a_400() {
    let bomb = gz(&vec![0; 8 << 20]);
    let head = |te: &str| {
        format!(
            "POST /v1/none/files.supplier.test/items HTTP/1.1\r\nHost: localhost\r\n\
             Tehas-Request-Id: req-9\r\nTehas-Deadline: {FAR}\r\n\
             Tehas-Port-Method: issues.list\r\nTransfer-Encoding: {te}\r\n\
             Connection: close\r\n\r\n"
        )
    };
    for (te, body) in [
        ("gzip, chunked", chunked(&bomb)),
        ("GZIP , Chunked", chunked(&bomb)),
        ("deflate, chunked", chunked(b"x")),
        ("identity, chunked", chunked(b"x")),
    ] {
        let sup = fake("supplier", ok_json()).await;
        let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
        let got = send_bytes(&run, &head(te), &body).await;
        assert_eq!(status_of(&got), 400, "{te}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{te}");
        assert!(sup.got.lock().unwrap().is_empty(), "{te}: sent on");
    }
    // Plain chunked is taken off whole, and the body goes on.
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_bytes(&run, &head("chunked"), &chunked(b"{\"a\":1}")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let seen = sup.got.lock().unwrap();
    assert_eq!(seen[0].body, b"{\"a\":1}");
    assert_eq!(seen[0].header("transfer-encoding"), None);
}

#[tokio::test]
async fn a_101_from_the_supplier_is_a_502() {
    let raw = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\
                Connection: Upgrade\r\n\r\nsmuggled"
        .to_vec();
    let run = start_forwarding(&origins(), supplier_at(raw_fake(raw).await)).await;
    let got = send_a(&run, &none_get("files.supplier.test/items")).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("answer"), "{got}");
    assert!(!got.contains("smuggled"), "{got}");
    let lines = lines(&run.records, 1).await;
    assert_eq!(lines[0].0.status, 502);
}

#[tokio::test]
async fn an_empty_request_body_marked_gzip_goes_on_as_it_came() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(
        &run,
        &request(
            "POST",
            "none",
            "files.supplier.test/items",
            "Content-Encoding: gzip\r\n",
            "",
            FAR,
        ),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let seen = sup.got.lock().unwrap();
    assert_eq!(seen[0].header("content-encoding"), Some(&b"gzip"[..]));
    assert!(seen[0].body.is_empty());
}

// The gateway's own refusal word and the `Tehas-Permissions` grammar
// (#1773 part c).

/// A gate refusal on the wire, one of each route kind, is a `400` with
/// `Tehas-Upstream-Error: protocol`, and nothing reaches the supplier.
#[tokio::test]
async fn a_gate_refusal_of_each_route_kind_carries_the_protocol_word() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let core = |method: &str, target: &str, extra: &str| {
        format!(
            "{method} {target} HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: r\r\n\
             Tehas-Deadline: {FAR}\r\n{extra}Connection: close\r\n\r\n"
        )
    };
    for text in [
        // none, person and adapter.
        request(
            "GET",
            "none",
            "files.supplier.test/items",
            "Cookie: a=b\r\n",
            "",
            FAR,
        ),
        request("GET", "person", "supplier.test/items", "", "", FAR),
        request("GET", "adapter", "supplier.test/items", "", "", FAR),
        // An unknown class and a path the rules refuse.
        request("GET", "other", "supplier.test/items", "", "", FAR),
        none_get("files.supplier.test/a//b"),
        // The core-only routes.
        core(
            "GET",
            "/v1/mint/cycle",
            "Tehas-Permissions: contents:write\r\n",
        ),
        core("POST", "/v1/signin/exchange", ""),
        core(
            "PUT",
            &format!("/v1/fetch/git:supplier.test/acme/web@{sha}"),
            "",
        ),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 400, "{text}: {got}");
        assert_eq!(
            header_of(&got, UPSTREAM_ERROR),
            Some("protocol"),
            "{text}: {got}"
        );
    }
    assert!(sup.got.lock().unwrap().is_empty());
}

/// A supplier's own `400` comes back without the gateway's word, and a
/// `Tehas-Upstream-Error` the supplier sets is never passed back, so a
/// supplier cannot pass its answer off as the gateway's own refusal.
#[tokio::test]
async fn a_suppliers_400_comes_back_without_the_protocol_word() {
    for (status, word) in [(400, "protocol"), (400, "destination"), (503, "busy")] {
        let sup = fake(
            "supplier",
            Script::Answer(
                status,
                vec![
                    ("content-type", "application/json".into()),
                    ("tehas-upstream-error", word.into()),
                ],
                b"{\"message\":\"Bad\"}".to_vec(),
            ),
        )
        .await;
        let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
        for text in [
            none_get("files.supplier.test/items"),
            person_get("supplier.test/items"),
        ] {
            let got = send_a(&run, &text).await;
            assert_eq!(status_of(&got), status, "{got}");
            assert_eq!(header_of(&got, UPSTREAM_ERROR), None, "{word}: {got}");
            assert_eq!(body_of(&got), "{\"message\":\"Bad\"}");
        }
        assert_eq!(sup.got.lock().unwrap().len(), 2, "both reached it");
    }
}

/// Sixteen `name:level` pairs, `a_perm` to `p_perm`, or more.
fn wire_pairs(n: u8) -> String {
    (b'a'..b'a' + n)
        .map(|c| format!("{}_perm:read", c as char))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The three requests that carry `value` in `Tehas-Permissions`: an
/// `adapter` request to a host listed with the credential, a mint, and a
/// `none` request to a host the factory may reach.
fn permissions_requests(value: &str) -> Vec<String> {
    let line = format!("Tehas-Permissions: {value}\r\n");
    vec![
        request("GET", "adapter", "supplier.test/items", &line, "", FAR),
        format!(
            "POST /v1/mint/cycle HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: r\r\n\
             Tehas-Deadline: {FAR}\r\n{line}Connection: close\r\n\r\n"
        ),
        request("GET", "none", "files.supplier.test/items", &line, "", FAR),
    ]
}

/// A `Tehas-Permissions` of the grammar passes the gate: `adapter` and
/// the mint reach their not served `503`, and `none` its supplier.
#[tokio::test]
async fn permissions_of_the_grammar_pass_on_the_wire() {
    for value in [
        "issues:read".to_owned(),
        "pull_requests:write issues:read _:read".to_owned(),
        wire_pairs(16),
    ] {
        let sup = fake("supplier", ok_json()).await;
        let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
        let texts = permissions_requests(&value);
        for (text, status) in texts.iter().zip([503, 503, 200]) {
            let got = send_a(&run, text).await;
            assert_eq!(status_of(&got), status, "{value:?}: {got}");
        }
        assert_eq!(sup.got.lock().unwrap().len(), 1, "{value:?}: none alone");
    }
}

/// A `Tehas-Permissions` outside the grammar is a `400` with the protocol
/// word on every route that carries it: nothing is minted (the mint is
/// refused, never answered) and nothing reaches the supplier, and each
/// refusal leaves its line. Leading and trailing spaces are the HTTP
/// parser's to drop before the gate reads the value; the gate's own laws
/// hold them.
#[tokio::test]
async fn permissions_outside_the_grammar_are_a_protocol_400_on_the_wire() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let refused = [
        wire_pairs(17),
        "issues:read issues:write".into(),
        "issues:admin".into(),
        "issues:Read".into(),
        String::new(),
        "issues:read  pulls:read".into(),
        "issues:read\tpulls:read".into(),
        "issues:read,pulls:read".into(),
        "issues2:read".into(),
        "is-sues:read".into(),
        "is.sues:read".into(),
        "issues".into(),
        "issues:read:write".into(),
        "issues:r\u{e9}ad".into(),
    ];
    for value in &refused {
        for text in permissions_requests(value) {
            let got = send_a(&run, &text).await;
            assert_eq!(status_of(&got), 400, "{value:?}: {got}");
            assert_eq!(
                header_of(&got, UPSTREAM_ERROR),
                Some("protocol"),
                "{value:?}: {got}"
            );
        }
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing went upstream");
    let n = refused.len() * 3;
    let lines = lines(&run.records, n).await;
    assert_eq!(lines.len(), n);
    for (l, _) in &lines {
        assert_eq!(l.status, 400, "no mint answered, nothing forwarded");
    }
}

/// Each request body the upstream does not take is a `400` of the
/// gateway's own, so it carries the protocol word as a refusal of the gate
/// does: over the cap, as it came or once inflated, an encoding other than
/// gzip or identity, gzip that does not inflate, a transfer coding other
/// than chunked, and a body that did not come whole. Nothing reaches the
/// supplier, and each refusal leaves its line with the route it named.
#[tokio::test]
async fn each_request_body_refusal_carries_the_protocol_word() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let head = |class: &str, host: &str, extra: &str| {
        let auth = if class == "person" {
            format!("Authorization: {PERSON_TOKEN}\r\n")
        } else {
            String::new()
        };
        format!(
            "POST /v1/{class}/{host}/items HTTP/1.1\r\nHost: localhost\r\n\
             Tehas-Request-Id: req-9\r\nTehas-Deadline: {FAR}\r\n\
             Tehas-Port-Method: issues.list\r\n{auth}{extra}Connection: close\r\n\r\n"
        )
    };
    let length = |n: usize| format!("Content-Length: {n}\r\n");
    let big = vec![b'x'; CAP + 1];
    let bomb = gz(&vec![b'a'; CAP * 4]);
    let cases: Vec<(&str, String, Vec<u8>)> = vec![
        ("over the cap", length(big.len()), big.clone()),
        (
            "over the cap once inflated",
            format!("Content-Encoding: gzip\r\n{}", length(bomb.len())),
            bomb.clone(),
        ),
        (
            "not gzip or identity",
            format!("Content-Encoding: br\r\n{}", length(1)),
            b"x".to_vec(),
        ),
        (
            "does not inflate",
            format!("Content-Encoding: gzip\r\n{}", length(8)),
            b"not gzip".to_vec(),
        ),
        (
            "a transfer coding other than chunked",
            "Transfer-Encoding: gzip, chunked\r\n".into(),
            chunked(&gz(b"x")),
        ),
        (
            "did not come whole",
            "Transfer-Encoding: chunked\r\n".into(),
            b"zz\r\nx\r\n0\r\n\r\n".to_vec(),
        ),
    ];
    let mut n = 0;
    for (class, host) in [("none", "files.supplier.test"), ("person", "supplier.test")] {
        for (what, extra, body) in &cases {
            let got = send_bytes(&run, &head(class, host, extra), body).await;
            assert_eq!(status_of(&got), 400, "{class} {what}: {got:.300}");
            assert_eq!(
                header_of(&got, UPSTREAM_ERROR),
                Some("protocol"),
                "{class} {what}: {got:.300}"
            );
            n += 1;
            let lines = lines(&run.records, n).await;
            let (l, text) = &lines[n - 1];
            assert_eq!(l.status, 400, "{class} {what}: {text}");
            assert_eq!(l.factory, "acme-web", "{text}");
            assert_eq!(l.class.as_deref(), Some(class), "{text}");
            assert_eq!(l.host.as_deref(), Some(host), "{text}");
            assert_eq!(l.path.as_deref(), Some("/items"), "{text}");
            assert_eq!(l.request_id.as_deref(), Some("req-9"), "{text}");
        }
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing went upstream");
}

/// A first line too long is a `400` of the gateway's own, read before the
/// HTTP parser reads anything, so it carries the protocol word; nothing
/// reaches the supplier, and it leaves its line.
#[tokio::test]
async fn an_over_long_first_line_carries_the_protocol_word() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let mut tls = connect(run.addr).await;
    let mut line = b"GET /v1/none/files.supplier.test/".to_vec();
    line.resize(FIRST_LINE_MAX + 1, b'a');
    tls.write_all(&line).await.unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(10)).await;
    assert_eq!(status_of(&got), 400, "{got:.200}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{got}");
    assert!(closed, "the connection stayed open");
    assert!(sup.got.lock().unwrap().is_empty(), "nothing went upstream");
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!((l.factory.as_str(), l.status), ("acme-web", 400), "{text}");
    assert_eq!(
        (&l.class, &l.host, &l.path),
        (&None, &None, &None),
        "{text}"
    );
}

/// A first line not complete in time is the same `400` with the same word.
#[tokio::test]
async fn a_late_first_line_carries_the_protocol_word() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let mut tls = connect(run.addr).await;
    tls.write_all(b"GET /v1/none/files.supplier.test/a")
        .await
        .unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(8)).await;
    assert_eq!(status_of(&got), 400, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{got}");
    assert!(closed, "the connection stayed open");
    assert!(sup.got.lock().unwrap().is_empty(), "nothing went upstream");
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!((l.factory.as_str(), l.status), ("acme-web", 400), "{text}");
    assert_eq!(
        (&l.class, &l.host, &l.path),
        (&None, &None, &None),
        "{text}"
    );
}

/// A head the HTTP parser cannot read is answered `400` by the parser
/// itself, before the gate sees a request: it carries no word and leaves
/// no line, and nothing reaches the supplier.
#[tokio::test]
async fn a_400_of_the_parser_for_a_broken_head_carries_no_word() {
    let sup = fake("supplier", ok_json()).await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let mut tls = connect(run.addr).await;
    tls.write_all(
        b"GET /v1/none/files.supplier.test/a HTTP/1.1\r\nHost: localhost\r\nno colon here\r\n\r\n",
    )
    .await
    .unwrap();
    let (got, _) = read_for(&mut tls, Duration::from_secs(10)).await;
    assert_eq!(status_of(&got), 400, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None, "{got}");
    assert!(sup.got.lock().unwrap().is_empty(), "nothing went upstream");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let text = std::fs::read_to_string(&run.records).unwrap_or_default();
    assert_eq!(text.lines().count(), 0, "{text}");
}

mod mint_laws;

/// Whether the settings take `cert` as the adapter listener's certificate
/// at load: a repository of its own whose `[gateway]` names the listener
/// `gw.example.org`, as each fixture certificate does, and gives `cert`.
fn the_settings_take(cert: &std::path::Path) -> Result<(), String> {
    let repo = testing::TestDir::new("gateway-adapter-settings");
    // The industry file's name, as settings gives it (of the example tree).
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let files =
        settings::workshop_files(&example, std::iter::empty::<(&str, &std::path::Path)>()).unwrap();
    std::fs::write(
        repo.join(&files[0].0),
        format!(
            "[github]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"git@github.com:acme/tehas.git\"\n\n\
             [pool.main]\nceiling = 4\nservers = [{{ url = \"http://fleet.example/v1\" }}]\n\n\
             [size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 1\n\n\
             [gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480/\"\nrecords = \"/var/lib/industry/gateway.jsonl\"\n\
             adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\nadapter_cert = {:?}\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
            cert.display().to_string()
        ),
    )
    .unwrap();
    std::fs::write(
        repo.join("models.json"),
        r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
    )
    .unwrap();
    settings::load(&repo)
        .map(|_| ())
        .map_err(|p| p.0.join("; "))
}

/// The listener serves exactly the fixture keys the settings take at load
/// (#1773): for every key of the settings' `adapter-upstream/keys`
/// fixtures, the settings' load and the listener's server config, built
/// from its certificate and key, give the same answer. It checks these
/// fixtures only. The load sees only what a certificate shows, so an RSA
/// key the listener refuses that the certificate cannot tell apart, such
/// as one of more than two primes, is taken at load. For `adapter_cert` it
/// is found when the gateway starts; the gateway does not load the key of
/// `adapter_cert_next`, so for the next certificate it is found only when
/// the gateway is moved onto it as `adapter_cert`, after factories already
/// hold its pin. An RSA modulus one bit short of 2048, 3072 or 4096 bits
/// is refused at load on purpose though the listener serves some of them,
/// so for those the load fails closed. The served set is also pinned by
/// name, so a fixture lost from the folder is caught.
#[test]
fn the_listener_serves_exactly_the_server_keys_the_settings_take() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../settings/tests/fixtures/adapter-upstream/keys");
    let mut names = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".key").map(str::to_owned)
        })
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names.len(), 18, "{names:?}");
    let mut served = Vec::new();
    for name in &names {
        let cert = dir.join(format!("{name}.pem"));
        let settings = the_settings_take(&cert);
        let listener = tls::read_identity(&cert, &dir.join(format!("{name}.key")))
            .and_then(|(chain, key)| tls::server_config(chain, key, Arc::new(Pins::new())));
        assert_eq!(
            settings.is_ok(),
            listener.is_ok(),
            "{name}: settings {settings:?}, listener {:?}",
            listener.err()
        );
        if listener.is_ok() {
            served.push(name.as_str());
        }
    }
    assert_eq!(
        served,
        ["ed25519", "p256", "p384", "rsa2048", "rsa3072", "rsa4096"]
    );
}
