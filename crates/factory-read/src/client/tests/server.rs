//! A factory of the tests' own: TLS with a certificate made here, and then
//! whatever bytes the test wants said. It keeps what it was sent.

use std::net::SocketAddr;
use std::pin::Pin;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use rustls::HandshakeKind;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert, ServerConfig};
use rustls::sign::CertifiedKey;
use rustls::version::{TLS12, TLS13};
use testing::TestDir;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

/// A certificate as a factory makes its own, with its private key.
pub(super) struct Pair {
    pub(super) cert: CertificateDer<'static>,
    pub(super) key: PrivateKeyDer<'static>,
    /// What openssl says the pin is.
    pub(super) spki: [u8; 32],
}

/// What the shell's `line` prints, run in `dir`.
pub(super) fn shell(dir: &TestDir, line: &str) -> Vec<u8> {
    let mut sh = Command::new("sh");
    let out = sh.args(["-ec", line]).current_dir(&**dir).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "openssl: {said}");
    out.stdout
}

impl Pair {
    pub(super) fn make() -> Pair {
        let dir = TestDir::new("factory-read-pair");
        let run = |line: &str| shell(&dir, line);
        run(
            "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
             -days 90 -subj /CN=tehas-read -keyout key.pem -out cert.pem",
        );
        let spki = run("openssl x509 -in cert.pem -noout -pubkey >pub.pem; \
             openssl pkey -pubin -in pub.pem -outform DER -out pub.der; \
             openssl dgst -sha256 -binary pub.der");
        Pair {
            cert: CertificateDer::from_pem_file(dir.join("cert.pem")).unwrap(),
            key: PrivateKeyDer::from_pem_file(dir.join("key.pem")).unwrap(),
            spki: spki.try_into().unwrap(),
        }
    }

    pub(super) fn config(&self) -> ServerConfig {
        shows(vec![self.cert.clone()], &self.key)
    }

    pub(super) fn config_of_1_2(&self) -> ServerConfig {
        config(vec![self.cert.clone()], &self.key, &[&TLS12])
    }

    /// Shows this certificate and signs with the key of `other`.
    pub(super) fn config_signed_by(&self, other: &Pair) -> ServerConfig {
        shows(vec![self.cert.clone()], &other.key)
    }
}

/// Shows one certificate, whether the key is its own or not.
#[derive(Debug)]
struct Shows(Arc<CertifiedKey>);

impl ResolvesServerCert for Shows {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

/// Shows `chain`, whatever it is, and signs with `key`.
pub(super) fn shows(
    chain: Vec<CertificateDer<'static>>,
    key: &PrivateKeyDer<'static>,
) -> ServerConfig {
    config(chain, key, &[&TLS13])
}

fn config(
    chain: Vec<CertificateDer<'static>>,
    key: &PrivateKeyDer<'static>,
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> ServerConfig {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let signs = provider.key_provider.load_private_key(key.clone_key());
    let shown = CertifiedKey::new(chain, signs.unwrap());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(Shows(Arc::new(shown))));
    // It offers all that the client must not take up.
    config.max_early_data_size = 1 << 14;
    config
}

/// What the server does once it has read a request.
#[derive(Clone)]
pub(super) enum Say {
    Bytes(Vec<u8>),
    /// These bytes again and again, with the pause before each.
    Forever(Vec<u8>, Duration),
    Pause(Duration),
    /// Leaves the connection open and says nothing more.
    Hold,
}

/// What the server saw of all its connections.
#[derive(Default)]
pub(super) struct Seen {
    pub(super) connections: AtomicUsize,
    /// The bytes on the wire, from the client.
    pub(super) wire: Mutex<Vec<u8>>,
    /// The bytes that TLS gave, from the client.
    pub(super) plain: Mutex<Vec<u8>>,
    /// The bytes said that the client's side took.
    pub(super) said: AtomicUsize,
    pub(super) names: Mutex<Vec<Option<String>>>,
    pub(super) kinds: Mutex<Vec<Option<HandshakeKind>>>,
    /// Requests under way, and the most there were.
    pub(super) open: AtomicUsize,
    pub(super) most: AtomicUsize,
}

impl Seen {
    pub(super) fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    pub(super) fn requests(&self) -> String {
        String::from_utf8(self.plain.lock().unwrap().clone()).unwrap()
    }

    /// Whether `text` stood on the wire as it is.
    pub(super) fn wire_holds(&self, text: &str) -> bool {
        let wire = self.wire.lock().unwrap();
        wire.windows(text.len()).any(|w| w == text.as_bytes())
    }
}

/// A stream whose incoming bytes are kept.
struct Kept<S>(S, Arc<Seen>);

impl<S: AsyncRead + Unpin> AsyncRead for Kept<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = into.filled().len();
        ready!(Pin::new(&mut self.0).poll_read(cx, into))?;
        let mut wire = self.1.wire.lock().unwrap();
        wire.extend_from_slice(&into.filled()[before..]);
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Kept<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

/// Serves one connection.
pub(super) async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    config: Arc<ServerConfig>,
    say: Vec<Say>,
    seen: Arc<Seen>,
) {
    seen.connections.fetch_add(1, Ordering::SeqCst);
    let stream = Kept(stream, Arc::clone(&seen));
    let Ok(mut tls) = TlsAcceptor::from(config).accept(stream).await else {
        return;
    };
    let shown = tls.get_ref().1;
    let name = shown.server_name().map(str::to_owned);
    seen.names.lock().unwrap().push(name);
    seen.kinds.lock().unwrap().push(shown.handshake_kind());
    let mut request = Vec::new();
    let mut some = [0; 4096];
    while !request.ends_with(b"\r\n\r\n") {
        match tls.read(&mut some).await {
            Ok(n @ 1..) => {
                request.extend_from_slice(&some[..n]);
                seen.plain.lock().unwrap().extend_from_slice(&some[..n]);
            }
            _ => return,
        }
    }
    let open = seen.open.fetch_add(1, Ordering::SeqCst) + 1;
    seen.most.fetch_max(open, Ordering::SeqCst);
    let _ = tell(&mut tls, say, &seen).await;
    seen.open.fetch_sub(1, Ordering::SeqCst);
    let _ = tls.shutdown().await;
}

async fn tell(
    tls: &mut (impl AsyncWrite + Unpin),
    say: Vec<Say>,
    seen: &Seen,
) -> std::io::Result<()> {
    for one in say {
        match one {
            Say::Bytes(bytes) => {
                tls.write_all(&bytes).await?;
                tls.flush().await?;
                seen.said.fetch_add(bytes.len(), Ordering::SeqCst);
            }
            Say::Forever(bytes, pause) => loop {
                tokio::time::sleep(pause).await;
                tls.write_all(&bytes).await?;
                tls.flush().await?;
                seen.said.fetch_add(bytes.len(), Ordering::SeqCst);
            },
            Say::Pause(time) => tokio::time::sleep(time).await,
            Say::Hold => std::future::pending().await,
        }
    }
    Ok(())
}

/// The server on a port of the loopback, until it is dropped.
pub(super) struct Server {
    pub(super) at: SocketAddr,
    pub(super) seen: Arc<Seen>,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    pub(super) async fn start(config: ServerConfig, say: Vec<Say>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let seen = Arc::new(Seen::default());
        let (config, all) = (Arc::new(config), Arc::clone(&seen));
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (config, seen) = (Arc::clone(&config), Arc::clone(&all));
                tokio::spawn(serve(stream, config, say.clone(), seen));
            }
        });
        Server { at, seen, task }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
