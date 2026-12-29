//! A factory's read interface on 127.0.0.1: TLS with a certificate made here,
//! and for each path the answer the test gives it. It runs on a thread of its
//! own, as [`crate::fake_mcp`] does. Whose keys it takes is the test's to hold:
//! it keeps what it was asked and with which key.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::version::TLS13;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

use crate::TestDir;

/// What the fake answers.
#[derive(Clone, Default)]
pub struct ReadScript {
    /// A path without its parameters to the HTTP status and the body. Another
    /// path is answered 404.
    pub answers: HashMap<String, (u16, String)>,
    /// A path and a part of its parameters to the answer in place of that, for a
    /// request that has them.
    pub refusals: Vec<(String, String, (u16, String))>,
    /// It takes each request and answers none.
    pub silent: bool,
}

impl ReadScript {
    pub fn answer(mut self, path: &str, status: u16, body: impl ToString) -> ReadScript {
        let answer = (status, body.to_string());
        self.answers.insert(path.to_owned(), answer);
        self
    }

    /// Answers `path` so where its parameters have `part` in them.
    pub fn refuse_with(
        mut self,
        path: &str,
        part: &str,
        status: u16,
        body: impl ToString,
    ) -> ReadScript {
        let answer = (status, body.to_string());
        self.refusals
            .push((path.to_owned(), part.to_owned(), answer));
        self
    }
}

/// One request the fake saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadSeen {
    /// The path with its parameters.
    pub path: String,
    /// The key it came with.
    pub key: String,
}

pub struct FakeRead {
    pub at: SocketAddr,
    /// The certificate's pin, as the factory's commands write it.
    pub pin: String,
    seen: Arc<Mutex<Vec<ReadSeen>>>,
    connections: Arc<AtomicUsize>,
    script: Arc<Mutex<ReadScript>>,
    /// Dropped with the fake, which ends its thread and closes its sockets.
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl FakeRead {
    /// The interface, which answers with `script`.
    pub fn start(script: ReadScript) -> FakeRead {
        start(script)
    }

    /// Answer from now on with `script`.
    pub fn set(&self, script: ReadScript) {
        *self.script.lock().unwrap() = script;
    }

    pub fn seen(&self) -> Vec<ReadSeen> {
        self.seen.lock().unwrap().clone()
    }

    /// The connections made, those among them that asked nothing.
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// A certificate as a factory makes its own, and its pin.
fn certificate() -> (TlsAcceptor, String) {
    let dir = TestDir::new("fake-read");
    let run = |line: &str| {
        let mut sh = Command::new("sh");
        let out = sh.args(["-ec", line]).current_dir(&*dir).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "openssl: {said}");
        out.stdout
    };
    run(
        "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
         -days 90 -subj /CN=tehas-read -keyout key.pem -out cert.pem",
    );
    let pin = run("openssl x509 -in cert.pem -noout -pubkey >pub.pem; \
         openssl pkey -pubin -in pub.pem -outform DER -out pub.der; \
         openssl dgst -sha256 -binary pub.der");
    let cert = CertificateDer::from_pem_file(dir.join("cert.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("key.pem")).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    let pin = pin.iter().map(|b| format!("{b:02x}")).collect();
    (TlsAcceptor::from(Arc::new(config)), pin)
}

fn start(script: ReadScript) -> FakeRead {
    let (tls, pin) = certificate();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let at = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let connections = Arc::new(AtomicUsize::new(0));
    let script = Arc::new(Mutex::new(script));
    let shared = (seen.clone(), connections.clone(), script.clone());
    let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let (seen, connections, script) = shared;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            loop {
                let stream = tokio::select! {
                    got = listener.accept() => got.unwrap().0,
                    _ = &mut stopped => return,
                };
                connections.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(answer(tls.clone(), stream, seen.clone(), script.clone()));
            }
        });
    });
    FakeRead {
        at,
        pin,
        seen,
        connections,
        script,
        _stop: stop,
    }
}

/// One connection, which has one request. None: it ended before that was whole.
async fn answer(
    tls: TlsAcceptor,
    stream: TcpStream,
    seen: Arc<Mutex<Vec<ReadSeen>>>,
    script: Arc<Mutex<ReadScript>>,
) -> Option<()> {
    let mut tls = tls.accept(stream).await.ok()?;
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(tls.read_u8().await.ok()?);
    }
    let head = String::from_utf8(head).unwrap();
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    let bearer = |line: &str| {
        let (name, value) = line.split_once(": ")?;
        let is = name.eq_ignore_ascii_case("authorization");
        value
            .strip_prefix("Bearer ")
            .filter(|_| is)
            .map(str::to_owned)
    };
    let key = head.lines().find_map(bearer).unwrap_or_default();
    let (route, parameters) = path.split_once('?').unwrap_or((&path, ""));
    let (route, parameters) = (route.to_owned(), parameters.to_owned());
    seen.lock().unwrap().push(ReadSeen { path, key });
    let script = script.lock().unwrap().clone();
    if script.silent {
        std::future::pending::<()>().await;
    }
    let none = (404, "null".to_owned());
    let refusal = script
        .refusals
        .iter()
        .find(|(of, part, _)| *of == route && parameters.contains(part.as_str()));
    let answer = script.answers.get(&route).unwrap_or(&none);
    let (status, body) = refusal.map_or(answer, |(_, _, answer)| answer);
    let whole = format!(
        "HTTP/1.1 {status} Said\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    tls.write_all(whole.as_bytes()).await.ok()?;
    tls.shutdown().await.ok()
}
