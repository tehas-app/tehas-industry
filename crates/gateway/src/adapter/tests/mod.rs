//! The adapter listener over a loopback port, with the checked-in test
//! certificates of `tests/fixtures/adapter` (made by its `make.sh`) and an
//! in-process rustls client. No network beyond loopback, no account.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Frame;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, ring};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, HandshakeKind, SignatureScheme, version};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsConnector;

use super::*;
use settings::view::{
    LISTENER_CERT_KEY_PATH, LISTENER_CERT_PATH, LISTENER_LOOPBACK, LISTENER_NAME, LISTENER_PORT,
};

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
        origins: Some(listed()),
        own_app: false,
        row: false,
        workshop: false,
    }
}

/// The listener's way beyond the door with nothing behind it: no App, so
/// nothing mints; no client, so no exchange; no entry reach, so nothing of
/// the forwarded classes is served.
fn idle() -> Reach {
    let holder = Arc::new(Holder::new(None, None));
    Reach {
        supplier: Arc::new(Supplier::new().unwrap()),
        minter: Arc::new(Minter::new(Arc::clone(&holder), api_host())),
        signin: Arc::new(Exchanger::new(holder, GITHUB_WEB, api_host())),
        table: None,
        key_missing: None,
        entry_origins: None,
        operations: None,
        released: None,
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
    /// The pins served: the laws of the rows look at them again and read
    /// back what a refusal said.
    live: Arc<LivePins>,
    /// The folder holding the records and, for the rows laws, the rows
    /// file.
    dir: PathBuf,
    _dir: testing::TestDir,
}

async fn start() -> Running {
    start_with(&[("a", "acme-web"), ("b", "acme-web")]).await
}

/// A running listener from a binding of clients: the pin of each client
/// letter maps to the named factory, whose repository is its name with
/// `web`.
async fn start_with(bind: &[(&str, &str)]) -> Running {
    start_behind(bind, Door::new(DOOR_MAX)).await
}

/// [`start_with`], with the places of `door`.
async fn start_behind(bind: &[(&str, &str)], door: Arc<Door>) -> Running {
    let dir = testing::TestDir::new("gateway-adapter");
    let mut pins = Pins::new();
    for (letter, factory) in bind {
        pins.insert(
            pin_of(letter),
            Bound {
                factory: (*factory).into(),
                repo: format!("{factory}/web"),
                origins: Some(listed()),
                own_app: false,
                row: false,
                workshop: false,
            },
        );
    }
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory: BTreeMap::new(),
        rows: Some(dir.path().join("rows.json")),
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
    };
    let ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    let records = ready.records.clone();
    let live = Arc::clone(&ready.live);
    let folder = dir.path().to_path_buf();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (queue, rx) = Queue::channel();
    let writer = tokio::spawn(write(records.clone(), rx));
    tokio::spawn(serve_with(ready, listener, door, queue, Some(writer)));
    Running {
        addr,
        records,
        live,
        dir: folder,
        _dir: dir,
    }
}

/// A running listener from a binding of clients as in [`start_with`], and
/// a rows file: `rows` as (client letter, row id, repository) and
/// `factories` as (client letter, factory name), each pin the fixture's.
/// The file stands in the folder, where the rows' laws write it again.
async fn start_rows(
    bind: &[(&str, &str)],
    rows: &[(&str, &str, &str)],
    factories: &[(&str, &str)],
) -> Running {
    let run = start_with(bind).await;
    // The rows file arrives after the start: the listener takes it on the
    // next look, as it must take a file root writes at any hour.
    write_rows(&run.dir.join("rows.json"), rows, factories);
    run.live.refresh();
    run
}

/// The rows file as root writes it: rows of (client letter, row id,
/// repository), and made pins of (client letter, factory name).
fn write_rows(path: &Path, rows: &[(&str, &str, &str)], factories: &[(&str, &str)]) {
    let row = |(letter, id, repo): &(&str, &str, &str)| {
        format!(
            "{{\"id\": \"{id}\", \"place\": \"host\", \"repository\": \"{repo}\", \"spki\": [\"{}\"]}}",
            hex_pin(letter)
        )
    };
    let made = |(letter, factory): &(&str, &str)| {
        format!(
            "{{\"factory\": \"{factory}\", \"spki\": [\"{}\"]}}",
            hex_pin(letter)
        )
    };
    let text = format!(
        "{{\"api\": 1, \"rows\": [{}], \"factories\": [{}]}}",
        rows.iter().map(row).collect::<Vec<_>>().join(", "),
        factories.iter().map(made).collect::<Vec<_>>().join(", ")
    );
    std::fs::write(path, text).unwrap();
}

/// The file's shape of a client's pin, as `make.sh` wrote it.
fn hex_pin(letter: &str) -> String {
    std::fs::read_to_string(fixture(&format!("client-{letter}.spki")))
        .unwrap()
        .trim()
        .to_owned()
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
    cause: Option<String>,
    port_method: Option<String>,
    verb: Option<String>,
    visibility: Option<String>,
}

/// The adapter records once they hold `n` lines, each with its text. The
/// listener answers first and writes the line after it, so a test that reads
/// the file for a line waits for it here.
async fn lines(path: &Path, n: usize) -> Vec<(Seen, String)> {
    for _ in 0..1500 {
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
        name: LISTENER_NAME.to_owned(),
        pins: Pins::new(),
        by_factory: BTreeMap::new(),
        rows: None,
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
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
        name: LISTENER_NAME.to_owned(),
        pins: Pins::new(),
        by_factory: BTreeMap::new(),
        rows: None,
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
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
    // A factory with no origins: refused at its destination.
    let (resp, line) = answer(&acme(), &idle(), &req, false, now).done().unwrap();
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
            cause: None,
            port_method: None,
            verb: None,
            visibility: None,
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
    // The cycle's route passes the gate and is not served: the minter holds
    // no App, so nothing is minted.
    let (resp, line) = answer(&acme(), &idle(), &core, false, now).done().unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resp.headers()[UPSTREAM_ERROR], "not-served");
    assert_eq!(
        (line.class, line.host, line.path),
        (Some("mint"), None, None)
    );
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
    lines(&run.records, 1).await;
    // Time for the line of a second request, which must not come.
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
        cause: None,
        port_method: None,
        verb: None,
        visibility: None,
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

#[tokio::test]
async fn the_door_admits_the_two_rooms_and_no_more() {
    let door = Door::new(DOOR_MAX);
    let from = Ipv4Addr::LOCALHOST.into();
    let mut held = Vec::new();
    for i in 0..DOOR_MAX {
        let place = door.enter(from).await;
        let place = place.unwrap_or_else(|| panic!("a door place was refused at {i}"));
        place.kept_after(async {}).await.expect("its own place");
        held.push(place);
    }
    assert_eq!(
        DOOR_MAX,
        CONNECTIONS_MAX + ROWS_MAX,
        "the door holds the two rooms"
    );
    assert!(
        door.enter(from).await.is_none(),
        "the door admitted past both rooms' number"
    );
    drop(held);
    assert!(
        door.enter(from).await.is_some(),
        "closed connections freed nothing"
    );
}

#[test]
fn the_factory_room_admits_its_number_and_no_more() {
    let limits = Limits::new();
    // Each connection enters as its own factory, so what fills is the
    // room, not a share of one.
    let mut held = Vec::new();
    for i in 0..CONNECTIONS_MAX {
        let permits = limits.enter_factory(&format!("f{i}"));
        assert!(permits.is_some(), "a room place was refused at {i}");
        held.push(permits.unwrap());
    }
    assert!(
        limits.enter_factory("one-more").is_none(),
        "the factories' room admitted past its number"
    );
    drop(held);
    assert!(
        limits.enter_factory("one-more").is_some(),
        "closed connections freed nothing"
    );
}

#[test]
fn the_rows_room_admits_its_number_and_no_more() {
    let limits = Limits::new();
    let mut held = Vec::new();
    for i in 0..ROWS_MAX {
        let permits = limits.enter_row(&format!("industry:{i:08x}"));
        assert!(permits.is_some(), "a room place was refused at {i}");
        held.push(permits.unwrap());
    }
    assert!(
        limits.enter_row("industry:ffffffff").is_none(),
        "the rows' room admitted past its number"
    );
    // The rooms are apart: a full rows' room takes nothing from the
    // factories', and the other way round.
    assert!(
        limits.enter_factory("acme-web").is_some(),
        "the rows fill the factories' room"
    );
    drop(held);
    assert!(
        limits.enter_row("industry:ffffffff").is_some(),
        "closed connections freed nothing"
    );
    let limits = Limits::new();
    let mut held = Vec::new();
    for i in 0..CONNECTIONS_MAX {
        held.push(limits.enter_factory(&format!("f{i}")).unwrap());
    }
    assert!(
        limits.enter_row("industry:0000abcd").is_some(),
        "the factories fill the rows' room"
    );
}

#[test]
fn the_factory_cap_binds_one_factory_alone() {
    let limits = Limits::new();
    let mut held = Vec::new();
    for i in 0..CONNECTIONS_PER_FACTORY_MAX {
        let permit = limits.enter_factory("acme-web");
        assert!(permit.is_some(), "a permit was refused at {i}");
        held.push(permit.unwrap());
    }
    assert!(
        limits.enter_factory("acme-web").is_none(),
        "a factory past its cap was admitted"
    );
    assert!(
        limits.enter_factory("globex-web").is_some(),
        "a factory pays for another's cap"
    );
    drop(held);
    assert!(
        limits.enter_factory("acme-web").is_some(),
        "closed connections freed nothing"
    );
}

/// The adapter host of tehas v2.2.1 answers 16 callers at once, each with
/// a connection of its own to the listener. A share below that number has
/// the listener close a request the host had begun to send, and a write
/// closed so ends as one that may have been done
/// (tehas-app/tehas-factory#5719).
#[test]
fn a_share_holds_every_connection_of_one_adapter_host() {
    let limits = Limits::new();
    let mut held = Vec::new();
    for i in 0..16 {
        let row = limits.enter_row("industry:0000abcd");
        assert!(row.is_some(), "a row's adapter host was refused at {i}");
        let factory = limits.enter_factory("acme-web");
        assert!(factory.is_some(), "a factory's was refused at {i}");
        held.push((row, factory));
    }
}

#[test]
fn the_row_cap_binds_one_row_alone() {
    let limits = Limits::new();
    let mut held = Vec::new();
    for i in 0..ROWS_PER_ROW_MAX {
        let permit = limits.enter_row("industry:0000abcd");
        assert!(permit.is_some(), "a permit was refused at {i}");
        held.push(permit.unwrap());
    }
    assert!(
        limits.enter_row("industry:0000abcd").is_none(),
        "a row past its cap was admitted"
    );
    assert!(
        limits.enter_row("industry:1000abcd").is_some(),
        "a row pays for another's cap"
    );
    drop(held);
    assert!(
        limits.enter_row("industry:0000abcd").is_some(),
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

/// A listener under its full load, its rooms full: the door let every
/// held connection in — their handshakes completed — and a fresh
/// connection of a full member is closed after its handshake and before
/// its first line, without an answer and without a line. The door's own
/// number is past what three certificates can hold open at once, so the
/// limits' law above pins it.
#[tokio::test]
async fn the_rooms_close_under_load_and_the_door_stands_open() {
    let run = start_rows(
        &[("a", "one-web"), ("b", "two-web")],
        &[("c", "0000abcd", "row/web")],
        &[],
    )
    .await;
    // The rooms filled to their shares: both factories and the row at
    // sixteen each.
    let mut held = Vec::new();
    for letter in ["a", "b"] {
        for _ in 0..CONNECTIONS_PER_FACTORY_MAX {
            held.push(connect_with(run.addr, letter).await);
        }
    }
    for _ in 0..ROWS_PER_ROW_MAX {
        held.push(connect_with(run.addr, "c").await);
    }
    // The door still admits: a fresh handshake of a full member completes.
    assert!(
        handshake_ok(run.addr, "a").await,
        "the door closed before the rooms had their say"
    );
    // Its room does not: closed after the handshake, without an answer.
    for letter in ["a", "b", "c"] {
        let got = send(
            run.addr,
            client(&[&version::TLS13], Some(letter), ALPN_H1),
            GOOD,
        )
        .await;
        refused_without_answer(&got);
    }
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
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory: BTreeMap::new(),
        rows: None,
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
    }
    .ready(&dir.path().join("records.jsonl"))
    .unwrap();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    // A queue the writer never reads: once its four places are taken, the
    // listener refuses rather than answer and lose a line.
    let (tx, mut rx) = mpsc::channel(4);
    tokio::spawn(serve_with(
        ready,
        listener,
        Door::new(DOOR_MAX),
        Queue { tx },
        None,
    ));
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
    /// A `200` that streams: these headers, then each chunk after its
    /// delay. The supplier of the sink laws.
    Stream(Vec<(&'static str, String)>, Vec<(Vec<u8>, Duration)>),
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
                        if let Script::Stream(headers, steps) = &script {
                            let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
                            let steps = steps.clone();
                            tokio::spawn(async move {
                                for (bytes, delay) in steps {
                                    tokio::time::sleep(delay).await;
                                    if tx.send(Ok(Bytes::from(bytes))).await.is_err() {
                                        return;
                                    }
                                }
                            });
                            let mut resp = Response::new(boxed_body(StreamBody { rx }));
                            *resp.status_mut() = StatusCode::OK;
                            for (n, v) in headers {
                                resp.headers_mut()
                                    .append(*n, HeaderValue::from_str(v).unwrap());
                            }
                            return Ok::<_, Infallible>(resp);
                        }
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
                            Script::Close | Script::Stream(..) => unreachable!(),
                        };
                        let mut resp = Response::new(boxed_body(Full::new(Bytes::from(body))));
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

/// A plain web server on loopback: the GitHub web root of the sign-in
/// laws, which the exchange asks over http, as the minting fake is asked
/// over the test CA. It answers as `script` routes and records what it
/// saw, in the same shape as [`fake`]'s supplier.
async fn webfake(script: Script) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let got = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&got);
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let (seen, script) = (Arc::clone(&seen), script.clone());
            tokio::spawn(async move {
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
                        if let Script::Stream(headers, steps) = &script {
                            let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
                            let steps = steps.clone();
                            tokio::spawn(async move {
                                for (bytes, delay) in steps {
                                    tokio::time::sleep(delay).await;
                                    if tx.send(Ok(Bytes::from(bytes))).await.is_err() {
                                        return;
                                    }
                                }
                            });
                            let mut resp = Response::new(boxed_body(StreamBody { rx }));
                            *resp.status_mut() = StatusCode::OK;
                            for (n, v) in headers {
                                resp.headers_mut()
                                    .append(*n, HeaderValue::from_str(v).unwrap());
                            }
                            return Ok::<_, Infallible>(resp);
                        }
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
                            Script::Close | Script::Stream(..) => unreachable!(),
                        };
                        let mut resp = Response::new(boxed_body(Full::new(Bytes::from(body))));
                        *resp.status_mut() = StatusCode::from_u16(status).unwrap();
                        for (n, v) in headers {
                            resp.headers_mut()
                                .append(n, HeaderValue::from_str(&v).unwrap());
                        }
                        Ok::<_, Infallible>(resp)
                    }
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(tcp), service)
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
            origins: Some(origins.iter().map(|(h, c)| ((*h).to_owned(), *c)).collect()),
            own_app: false,
            row: false,
            workshop: false,
        },
    );
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory: BTreeMap::new(),
        rows: None,
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier);
    let records = ready.records.clone();
    let live = Arc::clone(&ready.live);
    let folder = dir.path().to_path_buf();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    Running {
        addr,
        records,
        live,
        dir: folder,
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
async fn an_empty_list_refuses_every_none_and_person_request() {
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
async fn adapter_and_the_core_only_routes_answer_not_served() {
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

// The gateway's own refusal word (#1773 part c).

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
        // none and person.
        request(
            "GET",
            "none",
            "files.supplier.test/items",
            "Cookie: a=b\r\n",
            "",
            FAR,
        ),
        request("GET", "person", "supplier.test/items", "", "", FAR),
        // An unknown class and a path the rules refuse.
        request("GET", "other", "supplier.test/items", "", "", FAR),
        none_get("files.supplier.test/a//b"),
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
            "[adapter]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"git@github.com:acme/tehas.git\"\n\n\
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
        let listener =
            tls::read_identity(&cert, &dir.join(format!("{name}.key"))).and_then(|(chain, key)| {
                tls::server_config(
                    chain,
                    key,
                    Arc::new(LivePins::new(Pins::new(), BTreeMap::new(), None).unwrap()),
                )
            });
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

// Every industry has the adapter listener (#2913): the settings' three
// keys where they name it, the defaults where they name nothing, and the
// rows file beside the made certificate.

/// The settings file of a repository: `gateway` as given as its
/// `[gateway]`, beside the sections an init makes, with the App named.
/// `workshop` says whether the pool names its model servers and a
/// `models.json` stands: a host without a `[gateway]` must ask for no
/// gateway for them, which is another question than the listener's.
fn settings_repo_lines(gateway: &str, workshop: bool) -> String {
    let pool = if workshop {
        "[pool.main]\nceiling = 4\nservers = [{ url = \"http://fleet.example/v1\" }]\n\n"
    } else {
        "[pool.main]\nceiling = 4\n\n"
    };
    format!(
        "[adapter]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"git@github.com:acme/tehas.git\"\n\n\
         {pool}[size.small]\ncpus = 4\nmemory_gib = 8\nconcurrency = 1\n\n{gateway}"
    )
}

/// A settings repository of its own, its industry file as `gateway`
/// states the `[gateway]`; the folder stays alive with the returned
/// guard.
fn settings_repo(gateway: &str) -> (PathBuf, testing::TestDir) {
    settings_repo_at(gateway, true)
}

/// As [`settings_repo`], with `workshop` as in [`settings_repo_lines`].
fn settings_repo_at(gateway: &str, workshop: bool) -> (PathBuf, testing::TestDir) {
    let dir = testing::TestDir::new("gateway-adapter-settings-repo");
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let files =
        settings::workshop_files(&example, std::iter::empty::<(&str, &std::path::Path)>()).unwrap();
    std::fs::write(
        dir.join(&files[0].0),
        settings_repo_lines(gateway, workshop),
    )
    .unwrap();
    if workshop {
        std::fs::write(
            dir.join("models.json"),
            r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
        )
        .unwrap();
    }
    (dir.path().to_path_buf(), dir)
}

/// The settings of a 2.1 host that names its App and has no listener
/// pass the check: a refusal there would stop the host's upgrade. The
/// listener then stands on the defaults: the gateway's own listen address
/// at its port, industry's own name, and the certificate industry makes
/// itself. With no `[gateway]` at all the unit still runs the listener
/// alone, on the bridge address.
#[test]
fn a_host_without_a_listener_setting_passes_the_check_and_stands_the_defaults() {
    let (repo, _keep) = settings_repo(
        "[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480/\"\nrecords = \"/var/lib/industry/gateway.jsonl\"\n",
    );
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("the settings pass: {:?}", p.0));
    let setup = Setup::of(&s, |_| None).unwrap();
    assert_eq!(
        setup.listen.ip().to_string(),
        "192.0.2.1",
        "the gateway's own address"
    );
    assert_eq!(setup.listen.port(), LISTENER_PORT, "the listener's port");
    assert_eq!(setup.name, LISTENER_NAME, "industry's own name");
    assert_eq!(
        setup.cert,
        PathBuf::from(LISTENER_CERT_PATH),
        "the made certificate"
    );
    assert_eq!(setup.key, PathBuf::from(LISTENER_CERT_KEY_PATH), "its key");
    // With no `[gateway]` at all, and no model servers asking for one:
    // the loopback address, port and name.
    let (repo, _keep) = settings_repo_at("", false);
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("the settings pass: {:?}", p.0));
    let setup = Setup::of(&s, |_| None).unwrap();
    assert_eq!(
        setup.listen,
        SocketAddr::new(
            LISTENER_LOOPBACK
                .parse()
                .expect("the loopback address stands"),
            LISTENER_PORT
        )
    );
    assert_eq!(setup.name, LISTENER_NAME);
}

/// With no `[gateway]` section no bridge can stand: the settings' own
/// bridge reader says `init` puts the factories' bridge at that section's
/// listen address and refuses without it, so the factory in its container
/// cannot exist and the rows, units of the host itself, are the listener's
/// only clients. Loopback serves them.
#[test]
fn with_no_gateway_section_no_bridge_can_stand_and_the_rows_alone_are_clients() {
    let (repo, _keep) = settings_repo_at("", false);
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("the settings pass: {:?}", p.0));
    assert!(
        settings::bridge::bridge(&s).is_err(),
        "with no [gateway] no bridge can stand, as the settings' reader says",
    );
    let (name, port, address) = settings::view::listener_of(&s);
    assert_eq!(name, LISTENER_NAME);
    assert_eq!(port, LISTENER_PORT);
    assert_eq!(
        address, LISTENER_LOOPBACK,
        "the rows are units of the host, and loopback serves them",
    );
}

/// A half of the listener's three keys is refused, as today, in words
/// that name the key which is missing.
#[test]
fn a_half_named_listener_is_refused_naming_the_missing_key() {
    let base = "[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480/\"\nrecords = \"/var/lib/industry/gateway.jsonl\"\n";
    // An address without its certificate and key: the words name both.
    let (repo, _keep) = settings_repo(&format!("{base}adapter_listen = \"192.0.2.1:8481\"\n"));
    let e = settings::load(&repo).err().unwrap().0.join("; ");
    assert!(
        e.contains("adapter_listen needs adapter_cert and adapter_cert_key"),
        "{e}"
    );
    // A certificate without its address: the words name the address.
    let (repo, _keep) = settings_repo(&format!(
        "{base}adapter_cert = \"/etc/industry/adapter/listener.pem\"\nadapter_cert_key = \"/etc/industry/adapter/listener.key\"\n"
    ));
    let e = settings::load(&repo).err().unwrap().0.join("; ");
    assert!(e.contains("without adapter_listen"), "{e}");
}

// The App's secrets under both spellings: the reader takes the new name
// first and the old one with its carry notice, the pair answers both the
// App and the sign-in client, and a start with no key under either name
// stands, says the key it misses, and refuses every token ask with it.

/// The `[gateway]` of the App-secrets laws: the listener stands with the
/// pool's settings, and the repository's `[adapter]` names the App.
const GATEWAY_LINES: &str = "[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480/\"\nrecords = \"/var/lib/industry/gateway.jsonl\"\n";

/// The base64 of the one test App key, as industry's secrets hold it.
fn key_b64() -> String {
    let pem = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../testing/fixtures/test-app-key.pem"),
    )
    .unwrap();
    base64::Engine::encode(&base64::engine::general_purpose::STANDARD, pem)
}

/// The settings of the App-secrets laws, with `[adapter]` naming the App.
fn app_secret_settings() -> settings::Settings {
    let (repo, _keep) = settings_repo(GATEWAY_LINES);
    settings::load(&repo).unwrap_or_else(|p| panic!("the settings pass: {:?}", p.0))
}

/// The App-secret reader of the App-secrets laws: the value of `holds`
/// under the name it is asked, with every name it was asked recorded, in
/// the order it was asked.
fn asked_secret<'a>(
    holds: &'a [(&'static str, &'a str)],
    asked: &'a std::cell::RefCell<Vec<String>>,
) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        asked.borrow_mut().push(name.to_owned());
        holds
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.to_string())
    }
}

/// The six names a full pair of reads walks, each new spelling before its
/// old one.
const BOTH_NAMES: [&str; 6] = [
    settings::ADAPTER_APP_KEY,
    settings::GITHUB_APP_KEY,
    settings::ADAPTER_CLIENT_ID,
    settings::GITHUB_CLIENT_ID,
    settings::ADAPTER_CLIENT_SECRET,
    settings::GITHUB_CLIENT_SECRET,
];

/// A host whose setup wrote only the new spellings starts: the App and
/// the sign-in client carry those values, and the reader was asked the
/// new spelling before the old one of each name.
#[test]
fn the_gateway_starts_with_the_app_secrets_under_the_new_names_alone() {
    let s = app_secret_settings();
    let key = key_b64();
    let holds = [
        (settings::ADAPTER_APP_KEY, key.as_str()),
        (settings::ADAPTER_CLIENT_ID, "Iv1.new"),
        (settings::ADAPTER_CLIENT_SECRET, "new-secret"),
    ];
    let asked = std::cell::RefCell::new(Vec::new());
    let setup = Setup::of(&s, asked_secret(&holds, &asked)).unwrap();
    let app = setup.app.expect("the App stands under the new names alone");
    assert_eq!(app.id, 1, "the settings' [adapter] app_id");
    assert!(app.pem.contains("BEGIN RSA"), "the App carries the key");
    let client = setup.client.expect("the sign-in client too");
    assert_eq!(client.id(), "Iv1.new");
    assert_eq!(
        *asked.borrow(),
        BOTH_NAMES,
        "the new spelling of each name first"
    );
}

/// A host whose setup wrote only the old spellings starts as well: the
/// same values answer, and the reader was consulted for the new spelling
/// before the old one of each name.
#[test]
fn the_gateway_starts_with_the_app_secrets_under_the_old_names_alone() {
    let s = app_secret_settings();
    let key = key_b64();
    let holds = [
        (settings::GITHUB_APP_KEY, key.as_str()),
        (settings::GITHUB_CLIENT_ID, "Iv1.old"),
        (settings::GITHUB_CLIENT_SECRET, "old-secret"),
    ];
    let asked = std::cell::RefCell::new(Vec::new());
    let setup = Setup::of(&s, asked_secret(&holds, &asked)).unwrap();
    let app = setup.app.expect("the App stands under the old names alone");
    assert_eq!(app.id, 1);
    assert!(
        app.pem.contains("BEGIN RSA"),
        "the App carries the old name's key"
    );
    let client = setup.client.expect("the sign-in client too");
    assert_eq!(client.id(), "Iv1.old");
    assert_eq!(
        *asked.borrow(),
        BOTH_NAMES,
        "each name was asked new before old"
    );
}

/// Both spellings of all three, with different values: the new value wins
/// for the App and for the client, and the old spelling was read as well.
#[test]
fn both_spellings_answer_with_the_new_values_and_still_read_the_old() {
    let s = app_secret_settings();
    let key = key_b64();
    let holds = [
        (settings::ADAPTER_APP_KEY, key.as_str()),
        (settings::GITHUB_APP_KEY, "not-the-apps-key"),
        (settings::ADAPTER_CLIENT_ID, "Iv1.new"),
        (settings::GITHUB_CLIENT_ID, "Iv1.old"),
        (settings::ADAPTER_CLIENT_SECRET, "new-secret"),
        (settings::GITHUB_CLIENT_SECRET, "old-secret"),
    ];
    let asked = std::cell::RefCell::new(Vec::new());
    let setup = Setup::of(&s, asked_secret(&holds, &asked)).unwrap();
    assert!(setup.app.is_some(), "the new key won: the old is no key");
    let client = setup.client.expect("the client under the new names");
    assert_eq!(client.id(), "Iv1.new", "the new client id won");
    assert_eq!(*asked.borrow(), BOTH_NAMES, "the old spelling was read too");
}

/// A host with `[adapter]` and no key under either spelling is not
/// refused: the gateway serves the models too, so the start stands and
/// says one line naming the missing key and what stands still without it.
#[test]
fn a_keyless_start_stands_and_says_the_missing_key() {
    let s = app_secret_settings();
    let setup = Setup::of(&s, |_| None).unwrap();
    assert!(setup.app.is_none(), "there is no App to mint as");
    let line = setup
        .key_missing
        .expect("the start carries the missing key's line");
    assert!(line.why.contains(settings::ADAPTER_APP_KEY), "{}", line.why);
    assert!(
        line.why.contains("mint"),
        "what stands still without the key: {}",
        line.why
    );
}

/// The ask of a token on such a keyless start is refused, and the
/// refusal's words carry the same cause naming the missing key: never a
/// silent none.
#[tokio::test]
async fn a_token_ask_on_a_keyless_start_is_refused_naming_the_missing_key() {
    let s = app_secret_settings();
    let setup = Setup::of(&s, |_| None).unwrap();
    let holder = Arc::new(Holder::new(None, None));
    let reach = Reach {
        supplier: Arc::new(Supplier::new().unwrap()),
        minter: Arc::new(Minter::new(Arc::clone(&holder), api_host())),
        signin: Arc::new(Exchanger::new(holder, GITHUB_WEB, api_host())),
        table: None,
        key_missing: setup.key_missing,
        entry_origins: None,
        operations: None,
        released: None,
    };
    let core = Request::builder()
        .method("POST")
        .uri("/v1/mint/cycle")
        .header("tehas-request-id", "r-k")
        .header("tehas-deadline", "2999-01-01T00:00:00Z")
        .header(
            "tehas-permissions",
            "contents:write pull_requests:write issues:read",
        )
        .body(())
        .unwrap();
    let now: DateTime<Utc> = "2026-12-18T12:00:00Z".parse().unwrap();
    let (resp, line) = answer(&acme(), &reach, &core, false, now).done().unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resp.headers()[UPSTREAM_ERROR], "missing-key");
    let body = BodyExt::collect(resp.into_body()).await.unwrap().to_bytes();
    let words = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        words.contains(settings::ADAPTER_APP_KEY),
        "the refusal names the cause: {words}"
    );
    assert_eq!((line.class, line.status), (Some("mint"), 503));
    // The App question on the same keyless start is refused the same way:
    // the refusal names the missing key, never a silent none.
    let app = Request::builder()
        .method("GET")
        .uri("/v2/app")
        .header("tehas-request-id", "r-a")
        .header("tehas-deadline", "2999-01-01T00:00:00Z")
        .body(())
        .unwrap();
    let (resp, line) = answer(&acme(), &reach, &app, false, now).done().unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(resp.headers()[UPSTREAM_ERROR], "missing-key");
    assert_eq!((line.class, line.status), (Some("app"), 503));
}

/// The listener's own setup of the rows laws: a factory from `bind` and
/// a rows file at the folder, so the laws can write the file again.
async fn start_rows_at(bind: &[(&str, &str)], rows: &[(&str, &str, &str)]) -> Running {
    start_rows(bind, rows, &[]).await
}

/// The listener takes a new row without a restart: the pin nobody had is
/// refused, the file is written, and the next request of that pin stands
/// as its row.
#[tokio::test]
async fn a_new_row_is_taken_without_a_restart() {
    let run = start_rows_at(&[("a", "acme-web")], &[]).await;
    refused_in_handshake(
        &send(
            run.addr,
            client(&[&version::TLS13], Some("c"), ALPN_H1),
            GOOD,
        )
        .await,
    );
    write_rows(
        &run.dir.join("rows.json"),
        &[("c", "0000abcd", "row/web")],
        &[],
    );
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("c"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    // The row has no origins until the vetted entry list lands: its
    // requests reach nothing, and its name is on the line.
    assert_eq!(status_of(&got), 403, "{got:.200}");
    let l = lines(&run.records, 1).await;
    assert_eq!(l[0].0.factory, "industry:0000abcd");
    assert_eq!(l[0].0.status, 403);
}

/// A row that changed between reads takes effect: the file's new pin
/// stands for the row, and the old pin is refused.
#[tokio::test]
async fn a_row_that_changed_between_reads_takes_effect() {
    let run = start_rows_at(&[("a", "acme-web")], &[("b", "0000abcd", "row/one")]).await;
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("b"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 403, "{got:.200}");
    let l = lines(&run.records, 1).await;
    assert_eq!(l[0].0.factory, "industry:0000abcd");
    // The row moves to another key: the new one serves it, the old one
    // is refused at the handshake.
    write_rows(
        &run.dir.join("rows.json"),
        &[("c", "0000abcd", "row/two")],
        &[],
    );
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("c"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 403, "{got:.200}");
    let l = lines(&run.records, 2).await;
    assert_eq!(l[1].0.factory, "industry:0000abcd");
    refused_in_handshake(
        &send(
            run.addr,
            client(&[&version::TLS13], Some("b"), ALPN_H1),
            GOOD,
        )
        .await,
    );
}

/// The connections a row stands for end when its pin leaves the rows:
/// the request that comes after the leaving is answered nothing.
#[tokio::test]
async fn a_pin_gone_from_the_rows_ends_the_connections_it_stands_for() {
    let run = start_rows_at(&[("a", "acme-web")], &[("c", "0000abcd", "row/web")]).await;
    // A connection of the row stands, its request line not sent yet.
    let mut tls = connect_with(run.addr, "c").await;
    write_rows(&run.dir.join("rows.json"), &[], &[]);
    tls.write_all(GOOD.as_bytes()).await.unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(5)).await;
    assert!(!got.contains("HTTP/"), "an answer came: {got:.200}");
    assert!(closed, "the connection stayed open");
    let text = std::fs::read_to_string(&run.records).unwrap_or_default();
    assert_eq!(text.lines().count(), 0, "{text}");
}

/// A revoked pin stays out when two reads of the rows cross: the read
/// that started on the older file and commits last cannot stamp its
/// stale rows with the newer time, so the revoked pin is gone from the
/// stands and from the admits, and the next look reads afresh rather
/// than trusting a stamp two reads made. The cross is planted, never
/// waited for: the slow read holds between the file and the commit
/// until the law lets it go. The law also reads one reader alone: the
/// file is replaced while that one read pauses, and the pin is gone
/// when the read ends.
#[test]
fn a_revoked_pin_stays_out_when_two_reads_of_the_rows_cross() {
    let dir = testing::TestDir::new("gateway-rows-cross");
    let path = dir.path().join("rows.json");
    write_rows(&path, &[("c", "0000abcd", "row/web")], &[]);
    let live = Arc::new(LivePins::new(Pins::new(), BTreeMap::new(), Some(path.clone())).unwrap());
    live.refresh();
    let pin = pin_of("c");
    assert!(live.stands(&pin), "the row's pin stands at the start");
    // One more write, so a look sees a moved time and the slow read can
    // start while the pin still stands.
    write_rows(&path, &[("c", "0000abcd", "row/one")], &[]);
    let (entered, resume) = tls::plant_read_pause(&path);
    let slow = {
        let live = Arc::clone(&live);
        std::thread::spawn(move || live.refresh())
    };
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("the slow read reached its pause");
    // The operator revokes the row while that read stands open, and a
    // second reload runs whole in its place, committing the rows without
    // the revoked pin.
    write_rows(&path, &[], &[]);
    std::thread::sleep(Duration::from_millis(5));
    live.refresh();
    // The stale read may now commit: it must not bring the pin back.
    let _ = resume.send(());
    slow.join().unwrap();
    assert!(!live.stands(&pin), "the revoked pin stands after the cross");
    // One reader alone, nobody beside it: the file is replaced while
    // that one read pauses, and the pin is gone when the read ends.
    write_rows(&path, &[("c", "0000abcd", "row/two")], &[]);
    let (entered, resume) = tls::plant_read_pause(&path);
    let slow = {
        let live = Arc::clone(&live);
        std::thread::spawn(move || live.refresh())
    };
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("the slow single read reached its pause");
    write_rows(&path, &[], &[]);
    std::thread::sleep(Duration::from_millis(5));
    let _ = resume.send(());
    slow.join().unwrap();
    assert!(!live.stands(&pin), "the pin came back after one slow read");
    live.refresh();
    assert!(!live.stands(&pin), "next look brought the pin back");
    assert!(!live.admits(&pin), "the verifier admits the revoked pin");
}

/// A revoked pin stays out when the file is replaced by rename with its
/// old time kept: the stamp holds time, inode and length from one look,
/// so a replacement that fooled the time alone is seen.
#[test]
fn a_revoked_pin_stays_out_when_the_file_is_replaced_with_its_old_time() {
    let dir = testing::TestDir::new("gateway-rows-old-time");
    let path = dir.path().join("rows.json");
    write_rows(&path, &[("c", "0000abcd", "row/web")], &[]);
    let live = Arc::new(LivePins::new(Pins::new(), BTreeMap::new(), Some(path.clone())).unwrap());
    live.refresh();
    let pin = pin_of("c");
    assert!(live.stands(&pin), "the row's pin stands at the start");
    let kept = path.metadata().unwrap().modified().unwrap();
    let aside = dir.path().join("rows.next");
    write_rows(&aside, &[], &[]);
    let file = std::fs::File::options().write(true).open(&aside).unwrap();
    let times = std::fs::FileTimes::new().set_modified(kept);
    file.set_times(times).unwrap();
    drop(file);
    std::fs::rename(&aside, &path).unwrap();
    live.refresh();
    assert!(!live.stands(&pin), "the pin came back with the kept time");
    assert!(!live.admits(&pin), "the verifier admits the revoked pin");
}

/// A rows file that does not read keeps the old rows and says so: the
/// row of the last read stands on, and the refusal waits to be read.
#[tokio::test]
async fn a_file_that_does_not_read_keeps_the_old_rows_and_is_said() {
    let run = start_rows_at(&[("a", "acme-web")], &[("c", "0000abcd", "row/web")]).await;
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("c"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 403, "{got:.200}");
    assert!(run.live.said().is_none(), "nothing was said yet");
    std::fs::write(run.dir.join("rows.json"), "not json at all").unwrap();
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("c"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert_eq!(
        status_of(&got),
        403,
        "the old rows were dropped: {got:.200}"
    );
    let said = run.live.said().expect("the refusal is said");
    assert!(said.contains("does not read"), "{said}");
    let l = lines(&run.records, 2).await;
    assert_eq!(l[1].0.factory, "industry:0000abcd");
}

/// The rows stand in a room of their own, apart from the rooms of the
/// other adapter paths: a factory at its cap serves its rows all the
/// same, and a row at its share leaves the factory's room untouched.
#[tokio::test]
async fn rows_have_a_room_of_their_own_apart_from_the_factories() {
    let run = start_rows(
        &[("a", "acme-web")],
        &[("b", "0000abcd", "row/web"), ("c", "0000beef", "row/web")],
        &[],
    )
    .await;
    // The factory at its cap.
    let mut held = Vec::new();
    for _ in 0..CONNECTIONS_PER_FACTORY_MAX {
        held.push(connect_with(run.addr, "a").await);
    }
    // A row is served all the same, and its own name is on its line.
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("b"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 403, "{got:.200}");
    let l = lines(&run.records, 1).await;
    assert_eq!(l[0].0.factory, "industry:0000abcd");
    // A row at its share: the next of its own closes without an answer,
    // while the other row finds its room free.
    for _ in 0..ROWS_PER_ROW_MAX {
        held.push(connect_with(run.addr, "b").await);
    }
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("b"), ALPN_H1),
        GOOD,
    )
    .await;
    refused_without_answer(&got);
    let got = send(
        run.addr,
        client(&[&version::TLS13], Some("c"), ALPN_H1),
        GOOD,
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 403, "{got:.200}");
    let l = lines(&run.records, 2).await;
    assert_eq!(l[1].0.factory, "industry:0000beef");
    drop(held);
}

/// A made pin of the rows file binds as its factory, never as a row:
/// name, repository and origins of the settings' own binding, and its
/// line carries the factory's name.
#[tokio::test]
async fn a_made_pin_is_bound_as_its_factory_and_never_as_a_row() {
    let dir = testing::TestDir::new("gateway-adapter-made");
    let factory = Bound {
        factory: "acme-web".into(),
        repo: "acme/web".into(),
        origins: Some(listed()),
        own_app: false,
        row: false,
        workshop: false,
    };
    let mut pins = Pins::new();
    pins.insert(pin_of("a"), factory.clone());
    let mut by_factory = BTreeMap::new();
    by_factory.insert("acme-web".to_owned(), factory);
    let file = dir.path().join("rows.json");
    write_rows(&file, &[], &[("c", "acme-web")]);
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory,
        rows: Some(file),
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
    };
    let ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    let records = ready.records.clone();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    // The made pin reaches the factory's own routes, and its line names
    // the factory, never `industry:`.
    let got = send(addr, client(&[&version::TLS13], Some("c"), ALPN_H1), GOOD)
        .await
        .unwrap();
    assert!(got.starts_with("HTTP/1.1 503 "), "{got:.200}");
    let l = lines(&records, 1).await;
    assert_eq!(l[0].0.factory, "acme-web");
    assert!(!l[0].1.contains("industry:"), "{}", l[0].1);
}

/// A pin the settings and the file both claim is refused at the start,
/// and so is one pin two places of the file itself.
#[test]
fn a_pin_in_two_places_is_refused_at_start() {
    let dir = testing::TestDir::new("gateway-adapter-clash");
    let setup = |pins: Pins, rows: PathBuf| Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory: BTreeMap::new(),
        rows: Some(rows),
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
    };
    // The row claims the pin the settings gave to acme-web.
    let mut pins = Pins::new();
    pins.insert(pin_of("c"), acme());
    let file = dir.path().join("rows.json");
    write_rows(&file, &[("c", "0000abcd", "row/web")], &[]);
    let e = setup(pins, file)
        .ready(&dir.path().join("records.jsonl"))
        .err()
        .expect("a pin in two places stops the start");
    assert!(e.contains("one place"), "{e}");
    // One pin, two rows of the file.
    let file = dir.path().join("rows-two.json");
    std::fs::write(
        &file,
        format!(
            "{{\"api\": 1, \"rows\": [{{\"id\": \"0000abcd\", \"place\": \"host\", \"repository\": \"row/web\", \"spki\": [\"{p}\"]}}, \
             {{\"id\": \"0000beef\", \"place\": \"host\", \"repository\": \"row/web\", \"spki\": [\"{p}\"]}}], \"factories\": []}}",
            p = hex_pin("b")
        ),
    )
    .unwrap();
    let e = setup(Pins::new(), file)
        .ready(&dir.path().join("records-two.jsonl"))
        .err()
        .expect("one pin in two rows stops the start");
    assert!(e.contains("two places"), "{e}");
}

// The sink calls (#2913): what a sink produces rides on to the factory
// as a stream, its bounds cutting it where it stands.

/// A `none` request whose port method names the sink verb `verb`.
fn sink_get(target: &str, verb: &str) -> String {
    format!(
        "GET /v1/none/{target} HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-k\r\n\
         Tehas-Deadline: {FAR}\r\nTehas-Port-Method: sink.{verb}\r\nConnection: close\r\n\r\n"
    )
}

/// The fake's streaming body: each chunk after its delay, from a task of
/// its own.
struct StreamBody {
    rx: mpsc::Receiver<Result<Bytes, std::io::Error>>,
}

impl hyper::body::Body for StreamBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        match self.get_mut().rx.poll_recv(cx) {
            Poll::Ready(Some(chunk)) => Poll::Ready(Some(chunk.map(Frame::data))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// A sink's `200` rides on as it comes: the head and the first chunk
/// reach the factory while the supplier still holds the second, and the
/// rest follows.
#[tokio::test]
async fn a_sinks_answer_is_forwarded_as_it_comes() {
    let sup = fake(
        "supplier",
        Script::Stream(
            vec![("content-type", "application/octet-stream".into())],
            vec![
                (b"FIRST-chunk".to_vec(), Duration::ZERO),
                (b"SECOND-chunk".to_vec(), Duration::from_secs(3)),
            ],
        ),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let mut tls = connect(run.addr).await;
    tls.write_all(sink_get("files.supplier.test/blob", "download").as_bytes())
        .await
        .unwrap();
    // The head and the first chunk come while the supplier still holds
    // the second: nothing was stored before it went on.
    let (got, closed) = read_for(&mut tls, Duration::from_secs(1)).await;
    assert!(got.starts_with("HTTP/1.1 200 "), "{got:.200}");
    assert!(!closed, "the stream ended before the supplier was done");
    assert!(got.contains("FIRST-chunk"), "{got:.200}");
    assert!(
        !got.contains("SECOND-chunk"),
        "the whole answer came at once"
    );
    assert_eq!(
        header_of(&got, "content-type"),
        Some("application/octet-stream")
    );
    // The rest rides on too.
    let (rest, closed) = read_for(&mut tls, Duration::from_secs(8)).await;
    assert!(closed, "the stream never ended");
    assert!(rest.contains("SECOND-chunk"), "{rest}");
    // The one line of the record: the status was known with the head.
    let l = lines(&run.records, 1).await;
    assert_eq!(l[0].0.status, 200);
    // What the supplier was asked for: identity, so the stream is what
    // came.
    let g = sup.got.lock().unwrap();
    assert_eq!(g[0].header("accept-encoding"), Some(&b"identity"[..]));
}

/// A sink's answer of `gzip`, though `identity` was asked, is the
/// upstream's `502`, not a stream of compressed pieces.
#[tokio::test]
async fn a_sinks_answer_gzipped_though_identity_was_asked_is_refused() {
    let gz = {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        e.write_all(b"data").unwrap();
        e.finish().unwrap()
    };
    let sup = fake(
        "supplier",
        Script::Answer(200, vec![("content-encoding", "gzip".into())], gz),
    )
    .await;
    let run = start_forwarding(&origins(), supplier_at(sup.addr)).await;
    let got = send_a(&run, &sink_get("files.supplier.test/blob", "archive")).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("encoding"), "{got}");
}

/// A sink stream past its byte bound is cut where it stands: the pieces
/// that rode on are what the factory keeps, and no more.
#[tokio::test]
async fn a_sinks_stream_past_its_bytes_is_cut_where_it_stands() {
    let sup = fake(
        "supplier",
        Script::Stream(
            Vec::new(),
            vec![
                (b"AAAAAAAA".to_vec(), Duration::ZERO),
                (b"BBBBBBBB".to_vec(), Duration::ZERO),
                (b"CCCCCCCC".to_vec(), Duration::ZERO),
            ],
        ),
    )
    .await;
    let mut supplier = supplier_at(sup.addr);
    supplier.sink_max = 16;
    let run = start_forwarding(&origins(), supplier).await;
    let mut tls = connect(run.addr).await;
    tls.write_all(sink_get("files.supplier.test/blob", "fetch").as_bytes())
        .await
        .unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(5)).await;
    assert!(got.starts_with("HTTP/1.1 200 "), "{got:.200}");
    assert!(closed, "the stream was never cut");
    assert!(
        got.contains("AAAAAAAA") && got.contains("BBBBBBBB"),
        "{got}"
    );
    assert!(
        !got.contains("CCCCCCCC"),
        "the cap let a third chunk through"
    );
}

/// A sink stream that goes silent is ended at once by its own bound, not
/// held open until the supplier wakes: what was written stands.
#[tokio::test]
async fn a_sinks_stream_that_goes_silent_is_ended() {
    let sup = fake(
        "supplier",
        Script::Stream(
            Vec::new(),
            vec![
                (b"ALONE-chunk".to_vec(), Duration::ZERO),
                (b"NEVER-comes".to_vec(), Duration::from_secs(3)),
            ],
        ),
    )
    .await;
    let mut supplier = supplier_at(sup.addr);
    supplier.sink_silent = Duration::from_millis(200);
    let run = start_forwarding(&origins(), supplier).await;
    let mut tls = connect(run.addr).await;
    let began = std::time::Instant::now();
    tls.write_all(sink_get("files.supplier.test/blob", "download").as_bytes())
        .await
        .unwrap();
    let (got, closed) = read_for(&mut tls, Duration::from_secs(2)).await;
    assert!(got.starts_with("HTTP/1.1 200 "), "{got:.200}");
    assert!(closed, "the silent stream was never ended");
    assert!(got.contains("ALONE-chunk"), "{got}");
    assert!(!got.contains("NEVER-comes"), "{got}");
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "the silence held the stream: {:?}",
        began.elapsed()
    );
}

/// The credential laws of both versions: the mint table, the reach
/// fence and the two answers.
mod app_laws;
mod bench;
mod board_laws;
mod door_laws;
mod full_laws;
mod limit_laws;
mod mint_laws;
mod open_changes_laws;
mod person_laws;
mod public_files_laws;
mod public_text_laws;
mod release_laws;
mod rows_laws;
mod scope_laws;
mod session_laws;
mod shown_laws;
mod turned_away_laws;
