//! The way to the read interface over real sockets: the bridge's address, the
//! workshop's and each factory's are addresses of the loopback, and a factory
//! is a TLS server with a certificate of its own.

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::os::fd::AsFd;
use std::path::Path;
use std::process::Command;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, ServerConfig};
use testing::TestDir;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::task::JoinHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector, client::TlsStream};

use super::*;

mod attacks;

const BRIDGE: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 1);
const WORKSHOP: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);
const STRANGER: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 3);
const WEB: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 11);
const API: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 12);
const WEB_NAME: &str = "acme-web.incus";
const API_NAME: &str = "acme-api.incus";
/// No wait of a test is longer.
const WITHIN: Duration = Duration::from_secs(20);

/// The run's numbers with times that no test ends in.
fn unhurried() -> Limits {
    Limits {
        hello: 10 * WITHIN,
        quiet: 10 * WITHIN,
        last: 10 * WITHIN,
        total: 10 * WITHIN,
        ..LIMITS
    }
}

/// A forwarder that runs, its list and its log.
struct Run {
    dir: TestDir,
    at: SocketAddr,
    forwarder: Arc<Forwarder>,
    lines: Arc<Mutex<Vec<String>>>,
    serving: JoinHandle<()>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

impl Run {
    async fn start(limits: Limits, list: &str) -> Run {
        let dir = TestDir::new("read-forward");
        let factories = dir.path().join("factories");
        std::fs::write(&factories, list).unwrap();
        let listener = listen(SocketAddrV4::new(BRIDGE, 0)).unwrap();
        let at = listener.local_addr().unwrap();
        let setup = Setup {
            listen: SocketAddrV4::new(BRIDGE, at.port()),
            workshop: WORKSHOP,
            factories,
        };
        let lines = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&lines);
        let forwarder = Forwarder::new(setup, limits, move |line| log.lock().unwrap().push(line));
        let serving = Arc::clone(&forwarder);
        let serving = tokio::spawn(async move {
            serving.serve(listener).await;
        });
        Run {
            dir,
            at,
            forwarder,
            lines,
            serving,
        }
    }

    fn list(&self, text: impl AsRef<[u8]>) {
        let (new, at) = (
            self.dir.path().join("new"),
            self.dir.path().join("factories"),
        );
        std::fs::write(&new, text).unwrap();
        std::fs::rename(new, at).unwrap();
    }

    async fn from(&self, address: Ipv4Addr) -> TcpStream {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind((address, 0).into()).unwrap();
        socket.connect(self.at).await.unwrap()
    }

    async fn workshop(&self) -> TcpStream {
        self.from(WORKSHOP).await
    }

    fn said(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    /// Until `why` is in the log.
    async fn says(&self, why: Refused) {
        let want = format!("{NAME}: {why} (1 since the last line of this)");
        until(&want, || self.said().contains(&want)).await;
    }

    /// Until `n` places of factories are taken.
    async fn taken(&self, n: usize) {
        until(&format!("{n} places taken"), || {
            self.forwarder.places.open() == n
        })
        .await;
    }
}

async fn until(what: &str, holds: impl Fn() -> bool) {
    let end = Instant::now() + WITHIN;
    while !holds() {
        assert!(Instant::now() < end, "never came: {what}");
        sleep(Duration::from_millis(5)).await;
    }
}

async fn soon<T>(what: &str, work: impl Future<Output = T>) -> T {
    let ended = timeout(WITHIN, work).await;
    ended.unwrap_or_else(|_| panic!("did not end: {what}"))
}

/// What comes until the end, however the connection ends.
async fn rest(from: &mut (impl AsyncRead + Unpin)) -> Vec<u8> {
    let mut all = Vec::new();
    let _ = soon("the other side's end", from.read_to_end(&mut all)).await;
    all
}

/// A factory's own certificate and key.
struct Pair {
    cert: CertificateDer<'static>,
    server: Arc<ServerConfig>,
}

impl Pair {
    fn make() -> Pair {
        let dir = TestDir::new("read-forward-pair");
        let made = Command::new("openssl")
            .args(["req", "-x509", "-newkey", "ec", "-pkeyopt"])
            .args([
                "ec_paramgen_curve:P-256",
                "-nodes",
                "-subj",
                "/CN=tehas-read",
            ])
            .args(["-keyout", "key.pem", "-out", "cert.pem"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let cert = CertificateDer::from_pem_file(dir.path().join("cert.pem")).unwrap();
        let key = PrivateKeyDer::from_pem_file(dir.path().join("key.pem")).unwrap();
        let server = ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.clone()], key)
            .unwrap();
        Pair {
            cert,
            server: Arc::new(server),
        }
    }
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Trusts one certificate and no other, whatever name it was asked by.
#[derive(Debug)]
struct Pinned(CertificateDer<'static>);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if *cert == self.0 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("another certificate".to_owned()))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 alone".to_owned()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = provider().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, signed, &known)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn client(pin: &CertificateDer<'static>) -> Arc<ClientConfig> {
    let config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned(pin.clone())))
        .with_no_client_auth();
    Arc::new(config)
}

/// The TLS of the reader that trusts `pin`, asking for `name` over `on`.
async fn tls(
    on: TcpStream,
    name: &str,
    pin: &CertificateDer<'static>,
) -> std::io::Result<TlsStream<TcpStream>> {
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let connector = TlsConnector::from(client(pin));
    soon("the handshake", connector.connect(name, on)).await
}

/// The first bytes of rustls's own client, asking for `name`.
fn rustls_hello(name: &str) -> Vec<u8> {
    let pin = CertificateDer::from(vec![0]);
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let mut client = ClientConnection::new(client(&pin), name).unwrap();
    let mut hello = Vec::new();
    client.write_tls(&mut hello).unwrap();
    hello
}

/// The first bytes of openssl's own client, with `args`.
async fn openssl_hello(args: &[&str]) -> Vec<u8> {
    let listener = TcpListener::bind((BRIDGE, 0)).await.unwrap();
    let to = listener.local_addr().unwrap().to_string();
    let mut client = tokio::process::Command::new("openssl")
        .args(["s_client", "-connect", &to])
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let (mut from, _) = soon("openssl's call", listener.accept()).await.unwrap();
    let mut head = [0; 5];
    soon("a record", from.read_exact(&mut head)).await.unwrap();
    let mut body = vec![0; usize::from(u16::from_be_bytes([head[3], head[4]]))];
    soon("its body", from.read_exact(&mut body)).await.unwrap();
    client.kill().await.unwrap();
    [&head[..], &body].concat()
}

/// `body` after its length in `N` bytes.
fn sized<const N: usize>(body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len()).unwrap().to_be_bytes();
    [&length[4 - N..], body].concat()
}

/// A TLS record with a part of a handshake.
fn record(part: &[u8]) -> Vec<u8> {
    [&[22, 3, 1][..], &sized::<2>(part)].concat()
}

/// The server name extension with `names`, as the wire has it.
fn names(names: &[&[u8]]) -> Vec<u8> {
    let list = names.iter().flat_map(|n| [vec![0], sized::<2>(n)].concat());
    [
        vec![0, 0],
        sized::<2>(&sized::<2>(&list.collect::<Vec<_>>())),
    ]
    .concat()
}

/// A hello written out here, with `extensions` beside what rustls wants of
/// each hello.
fn hello_with(extensions: &[Vec<u8>]) -> Vec<u8> {
    let schemes = [vec![0, 13], sized::<2>(&sized::<2>(&[4, 3]))].concat();
    let extensions = [extensions.concat(), schemes].concat();
    let body = [
        vec![3, 3],
        vec![7; 32],
        vec![0],
        sized::<2>(&[0x13, 1]),
        sized::<1>(&[0]),
        sized::<2>(&extensions),
    ];
    record(&[vec![1], sized::<3>(&body.concat())].concat())
}

/// A factory that does `each` with every connection it gets.
struct Factory {
    at: SocketAddr,
    taken: Arc<Mutex<usize>>,
    serving: JoinHandle<()>,
}

impl Drop for Factory {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

impl Factory {
    async fn start<F: Future<Output = ()> + Send + 'static>(
        on: Ipv4Addr,
        each: impl Fn(TcpStream) -> F + Send + 'static,
    ) -> Factory {
        let listener = TcpListener::bind((on, 0)).await.unwrap();
        let at = listener.local_addr().unwrap();
        let taken = Arc::new(Mutex::new(0));
        let count = Arc::clone(&taken);
        let serving = tokio::spawn(async move {
            loop {
                let (stream, peer) = listener.accept().await.unwrap();
                assert_eq!(peer.ip(), IpAddr::V4(BRIDGE), "the host's own address");
                *count.lock().unwrap() += 1;
                tokio::spawn(each(stream));
            }
        });
        Factory { at, taken, serving }
    }

    /// One that ends TLS with `pair` and answers what it is asked, twice over,
    /// after `word`.
    async fn answering(on: Ipv4Addr, pair: &Pair, word: &'static str) -> Factory {
        let acceptor = TlsAcceptor::from(Arc::clone(&pair.server));
        Factory::start(on, move |stream| {
            let acceptor = acceptor.clone();
            async move {
                let Ok(mut stream) = acceptor.accept(stream).await else {
                    return;
                };
                let mut asked = vec![0; 1024];
                let n = stream.read(&mut asked).await.unwrap_or(0);
                let answer = [word.as_bytes(), &asked[..n], &asked[..n]].concat();
                let _ = stream.write_all(&answer).await;
                let _ = stream.shutdown().await;
                let _ = stream.read(&mut asked).await;
            }
        })
        .await
    }

    /// One that takes connections, and neither reads nor says anything.
    async fn silent(on: Ipv4Addr) -> Factory {
        Factory::start(on, |stream| async move {
            let _stream = stream;
            std::future::pending::<()>().await;
        })
        .await
    }

    /// One that says back each byte it gets, and ends when the caller does.
    async fn echo(on: Ipv4Addr) -> Factory {
        Factory::start(on, |mut stream| async move {
            let (mut from, mut to) = stream.split();
            let _ = tokio::io::copy(&mut from, &mut to).await;
            let _ = to.shutdown().await;
        })
        .await
    }

    fn line(&self, name: &str) -> String {
        format!("{name} {}\n", self.at)
    }

    fn taken(&self) -> usize {
        *self.taken.lock().unwrap()
    }
}

/// Sends `bytes` from the workshop and looks that it is closed with no byte.
async fn nothing_for(run: &Run, bytes: &[u8]) {
    let mut caller = run.workshop().await;
    let _ = caller.write_all(bytes).await;
    assert_eq!(rest(&mut caller).await, b"", "a refused caller got bytes");
}

/// `count` bytes that repeat at no short distance.
fn pattern(count: usize) -> Vec<u8> {
    let mut state = 1_u32;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_be_bytes()[1]
    };
    (0..count).map(next).collect()
}

#[tokio::test]
async fn a_reader_with_the_pin_gets_the_whole_answer_of_the_factory_it_names() {
    let (web, api) = (Pair::make(), Pair::make());
    let one = Factory::answering(WEB, &web, "web:").await;
    let two = Factory::answering(API, &api, "api:").await;
    let list = one.line(WEB_NAME) + &two.line(API_NAME);
    let run = Run::start(unhurried(), &list).await;
    for (name, pin, want) in [
        (WEB_NAME, &web.cert, "web:askask"),
        (API_NAME, &api.cert, "api:askask"),
        ("ACME-api.Incus", &api.cert, "api:askask"),
    ] {
        let mut reader = tls(run.workshop().await, name, pin).await.unwrap();
        reader.write_all(b"ask").await.unwrap();
        let mut got = String::new();
        let whole = soon("the answer", reader.read_to_string(&mut got)).await;
        whole.expect("the answer has TLS's own end");
        assert_eq!(got, want);
    }
    // The name chose the factory, and the pin decides.
    let wrong = tls(run.workshop().await, WEB_NAME, &api.cert).await;
    let why = wrong.expect_err("another factory's pin").to_string();
    assert!(why.contains("another certificate"), "{why}");
    run.taken(0).await;
    assert_eq!(run.said(), [""; 0]);
}

#[tokio::test]
async fn eight_mebibytes_pass_each_way_as_they_are() {
    let factory = Factory::echo(WEB).await;
    let run = Run::start(unhurried(), &factory.line(WEB_NAME)).await;
    let sent = [rustls_hello(WEB_NAME), pattern(8 << 20)].concat();
    let mut caller = run.workshop().await;
    let (mut from, mut to) = caller.split();
    let send = async {
        to.write_all(&sent).await.unwrap();
        to.shutdown().await.unwrap();
    };
    let ((), got) = tokio::join!(send, rest(&mut from));
    assert_eq!(got.len(), sent.len());
    let first = got.iter().zip(&sent).position(|(a, b)| a != b);
    assert_eq!(first, None, "the first byte that differs");
}

#[tokio::test]
async fn a_caller_that_is_not_the_workshop_gets_nothing() {
    let factory = Factory::echo(WEB).await;
    let run = Run::start(unhurried(), &factory.line(WEB_NAME)).await;
    for address in [STRANGER, WEB, BRIDGE] {
        let mut caller = run.from(address).await;
        let _ = caller.write_all(&rustls_hello(WEB_NAME)).await;
        assert_eq!(rest(&mut caller).await, b"", "{address}");
    }
    run.says(Refused::Caller).await;
    assert_eq!(factory.taken(), 0);
    // The same words of the workshop's do pass.
    let mut caller = run.workshop().await;
    caller.write_all(&rustls_hello(WEB_NAME)).await.unwrap();
    caller.shutdown().await.unwrap();
    assert_eq!(rest(&mut caller).await.len(), rustls_hello(WEB_NAME).len());
}

#[tokio::test]
async fn a_hello_without_one_known_name_is_refused_and_its_name_not_said() {
    let factory = Factory::echo(WEB).await;
    let web = WEB_NAME.as_bytes();
    let whole = hello_with(&[names(&[web])]);
    let long = [vec![0, 21], sized::<2>(&vec![0; hello::MOST])].concat();
    let mut spoiled = whole.clone();
    spoiled[5] = 2;
    for (what, bytes, why) in [
        ("no name", hello_with(&[]), Refused::NoName),
        (
            "a dot at its end",
            hello_with(&[names(&[b"acme-web.incus."])]),
            Refused::Unknown,
        ),
        (
            "an unknown name",
            rustls_hello("other.incus"),
            Refused::Unknown,
        ),
        (
            "a longer name",
            rustls_hello("a.acme-web.incus"),
            Refused::Unknown,
        ),
        (
            "a part of a name",
            rustls_hello("acme-web"),
            Refused::Unknown,
        ),
        ("an address", rustls_hello("127.0.0.11"), Refused::NoName),
        (
            "a name twice",
            hello_with(&[names(&[web, web])]),
            Refused::NotHello,
        ),
        (
            "two names",
            hello_with(&[names(&[web, b"b.incus"])]),
            Refused::NotHello,
        ),
        (
            "two extensions",
            hello_with(&[names(&[web]), names(&[web])]),
            Refused::NotHello,
        ),
        (
            "no DNS name",
            hello_with(&[names(&[b"acme web\n\x1b[31m"])]),
            Refused::NotHello,
        ),
        (
            "an address as a name",
            hello_with(&[names(&[b"127.0.0.11"])]),
            Refused::NoName,
        ),
        (
            "a zero byte",
            hello_with(&[names(&[b"acme-web.incus\0"])]),
            Refused::NotHello,
        ),
        (
            "plain HTTP",
            b"GET /v1/status HTTP/1.1\r\n\r\n".to_vec(),
            Refused::NotHello,
        ),
        ("another message", spoiled, Refused::NotHello),
        (
            "a long hello",
            hello_with(&[names(&[web]), long]),
            Refused::TooLong,
        ),
    ] {
        let run = Run::start(unhurried(), &factory.line(WEB_NAME)).await;
        nothing_for(&run, &bytes).await;
        run.says(why).await;
        assert_eq!(run.said().len(), 1, "{what}: {:?}", run.said());
        for said in run.said() {
            assert!(
                !said.contains(".incus") && !said.contains(char::is_control),
                "{said}"
            );
        }
        assert_eq!(factory.taken(), 0, "{what} reached the factory");
    }
    // The hello that these were made from is a good one.
    let run = Run::start(unhurried(), &factory.line(WEB_NAME)).await;
    let mut caller = run.workshop().await;
    caller.write_all(&whole).await.unwrap();
    caller.shutdown().await.unwrap();
    assert_eq!(rest(&mut caller).await, whole);
}

#[tokio::test]
async fn a_hello_in_parts_reaches_the_factory_byte_for_byte() {
    let factory = Factory::echo(WEB).await;
    let run = Run::start(unhurried(), &factory.line(WEB_NAME)).await;
    let openssl = openssl_hello(&["-servername", WEB_NAME]).await;
    let old = openssl_hello(&["-servername", WEB_NAME, "-tls1_2"]).await;
    for hello in [rustls_hello(WEB_NAME), openssl, old] {
        let in_records: Vec<u8> = hello[5..].chunks(7).flat_map(record).collect();
        for (bytes, at_once) in [
            (&hello, 9000),
            (&hello, 1),
            (&in_records, 9000),
            (&in_records, 5),
        ] {
            let mut caller = run.workshop().await;
            caller.set_nodelay(true).unwrap();
            for part in bytes.chunks(at_once) {
                caller.write_all(part).await.unwrap();
                tokio::task::yield_now().await;
            }
            // What comes behind a hello is no matter of its reader's.
            caller.write_all(b"and more").await.unwrap();
            caller.shutdown().await.unwrap();
            assert_eq!(rest(&mut caller).await, [bytes, &b"and more"[..]].concat());
        }
    }
    assert_eq!(run.said(), [""; 0]);
}

#[tokio::test]
async fn a_hello_with_more_behind_it_at_once_passes_whole() {
    let factory = Factory::echo(WEB).await;
    let run = Run::start(unhurried(), &factory.line(WEB_NAME)).await;
    // The record that some clients send behind their hello, in the same write.
    let bytes = [rustls_hello(WEB_NAME), vec![20, 3, 3, 0, 1, 1]].concat();
    let mut caller = run.workshop().await;
    caller.write_all(&bytes).await.unwrap();
    caller.shutdown().await.unwrap();
    assert_eq!(rest(&mut caller).await, bytes);
}

#[tokio::test]
async fn a_hello_that_does_not_come_ends_at_its_time() {
    let factory = Factory::echo(WEB).await;
    let limits = Limits {
        hello: Duration::from_millis(400),
        ..unhurried()
    };
    let run = Run::start(limits, &factory.line(WEB_NAME)).await;
    let began = Instant::now();
    let mut caller = run.workshop().await;
    let (mut from, mut to) = caller.split();
    let slowly = async {
        // A byte now and then is no more time.
        for byte in rustls_hello(WEB_NAME) {
            if to.write_all(&[byte]).await.is_err() {
                break;
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    let got = tokio::select! {
        got = rest(&mut from) => got,
        () = slowly => panic!("the whole hello was taken"),
    };
    assert_eq!(got, b"");
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
    run.says(Refused::Slow).await;
    assert!(run.forwarder.unnamed.lock().unwrap().open.is_empty());
    assert_eq!(factory.taken(), 0);
}

#[tokio::test]
async fn idle_callers_without_a_name_give_way_to_a_reader() {
    let factory = Factory::echo(WEB).await;
    let run = Run::start(unhurried(), &factory.line(WEB_NAME)).await;
    let mut idle = Vec::new();
    for _ in 0..LIMITS.unnamed + 8 {
        idle.push(run.workshop().await);
    }
    let mut caller = run.workshop().await;
    let hello = rustls_hello(WEB_NAME);
    caller.write_all(&hello).await.unwrap();
    caller.shutdown().await.unwrap();
    assert_eq!(rest(&mut caller).await, hello);
    // The oldest went, and no more than had to.
    for gone in idle.iter_mut().take(8) {
        assert_eq!(rest(gone).await, b"");
    }
    run.says(Refused::GaveWay).await;
    let left = idle.last_mut().unwrap();
    left.write_all(&hello).await.unwrap();
    left.shutdown().await.unwrap();
    assert_eq!(rest(left).await, hello);
}

#[tokio::test]
async fn one_factory_never_has_all_places_and_each_end_gives_one_back() {
    let (web, api) = (Factory::silent(WEB).await, Factory::echo(API).await);
    let list = web.line(WEB_NAME) + &api.line(API_NAME);
    let run = Run::start(unhurried(), &list).await;
    let hello = rustls_hello(WEB_NAME);
    let mut open = Vec::new();
    for _ in 0..LIMITS.each {
        let mut caller = run.workshop().await;
        caller.write_all(&hello).await.unwrap();
        open.push(caller);
    }
    run.taken(LIMITS.each).await;
    nothing_for(&run, &hello).await;
    let SocketAddr::V4(at) = web.at else {
        panic!("an address of the loopback");
    };
    run.says(Refused::Full(at)).await;
    // The other factory is reached meanwhile.
    let mut caller = run.workshop().await;
    let other = rustls_hello(API_NAME);
    caller.write_all(&other).await.unwrap();
    caller.shutdown().await.unwrap();
    assert_eq!(rest(&mut caller).await, other);
    run.taken(LIMITS.each).await;
    until("every connection at the factory", || {
        web.taken() == LIMITS.each
    })
    .await;
    // A caller that goes with a reset gives its place back at once.
    let gone = open.pop().unwrap();
    gone.set_zero_linger().unwrap();
    drop(gone);
    run.taken(LIMITS.each - 1).await;
    let mut caller = run.workshop().await;
    caller.write_all(&hello).await.unwrap();
    run.taken(LIMITS.each).await;
}

#[tokio::test]
async fn all_places_together_have_an_end_and_come_back() {
    let (web, api) = (Factory::echo(WEB).await, Factory::echo(API).await);
    let list = web.line(WEB_NAME) + &api.line(API_NAME);
    let limits = Limits {
        all: 1,
        ..unhurried()
    };
    let run = Run::start(limits, &list).await;
    let mut first = run.workshop().await;
    first.write_all(&rustls_hello(WEB_NAME)).await.unwrap();
    run.taken(1).await;
    nothing_for(&run, &rustls_hello(API_NAME)).await;
    assert_eq!(api.taken(), 0);
    first.shutdown().await.unwrap();
    rest(&mut first).await;
    run.taken(0).await;
    let mut next = run.workshop().await;
    let hello = rustls_hello(API_NAME);
    next.write_all(&hello).await.unwrap();
    next.shutdown().await.unwrap();
    assert_eq!(rest(&mut next).await, hello);
}

/// A caller with a hello on its way to a factory of `limits`.
async fn begun(limits: Limits, factory: &Factory) -> (Run, TcpStream) {
    let run = Run::start(limits, &factory.line(WEB_NAME)).await;
    let mut caller = run.workshop().await;
    caller.write_all(&rustls_hello(WEB_NAME)).await.unwrap();
    run.taken(1).await;
    (run, caller)
}

#[tokio::test]
async fn a_connection_where_nothing_moves_is_ended() {
    let factory = Factory::silent(WEB).await;
    let limits = Limits {
        quiet: Duration::from_millis(300),
        ..unhurried()
    };
    let (run, mut caller) = begun(limits, &factory).await;
    assert_eq!(rest(&mut caller).await, b"");
    run.taken(0).await;
    // A caller that reads nothing stops the factory that would tell it more.
    let endless = Factory::start(API, |mut stream| async move {
        while stream.write_all(&[7; 4096]).await.is_ok() {}
    })
    .await;
    let (run, caller) = begun(limits, &endless).await;
    run.taken(0).await;
    drop(caller);
}

#[tokio::test]
async fn a_connection_that_goes_on_and_on_is_ended() {
    let factory = Factory::start(WEB, |mut stream| async move {
        while stream.write_all(b"more").await.is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let limits = Limits {
        quiet: Duration::from_millis(400),
        total: Duration::from_millis(1200),
        ..unhurried()
    };
    let began = Instant::now();
    let (run, mut caller) = begun(limits, &factory).await;
    assert!(!rest(&mut caller).await.is_empty());
    let lasted = began.elapsed();
    assert!(
        lasted >= limits.total,
        "what moves is not quiet: {lasted:?}"
    );
    assert!(lasted < Duration::from_secs(8), "{lasted:?}");
    run.taken(0).await;
}

#[tokio::test]
async fn an_answer_goes_on_after_the_caller_ended_its_side() {
    let factory = Factory::start(WEB, |mut stream| async move {
        let mut asked = Vec::new();
        // The caller's end is passed on, and what follows still arrives.
        stream.read_to_end(&mut asked).await.unwrap();
        sleep(Duration::from_millis(200)).await;
        stream.write_all(&pattern(1 << 20)).await.unwrap();
    })
    .await;
    let (_run, mut caller) = begun(unhurried(), &factory).await;
    caller.shutdown().await.unwrap();
    assert!(
        rest(&mut caller).await == pattern(1 << 20),
        "not the whole answer"
    );
}

#[tokio::test]
async fn a_factorys_end_is_passed_on_and_the_caller_has_a_short_time_after_it() {
    let (told, mut ended) = tokio::sync::mpsc::unbounded_channel();
    let factory = Factory::start(WEB, move |mut stream| {
        let told = told.clone();
        async move {
            stream.write_all(b"answer").await.unwrap();
            stream.shutdown().await.unwrap();
            let mut said = Vec::new();
            let _ = stream.read_to_end(&mut said).await;
            let _ = told.send(said);
        }
    })
    .await;
    let limits = Limits {
        last: Duration::from_millis(500),
        ..unhurried()
    };
    let (run, mut caller) = begun(limits, &factory).await;
    assert_eq!(rest(&mut caller).await, b"answer");
    // What the caller still says goes to the factory.
    caller.write_all(b"bye").await.unwrap();
    let said = soon("the factory's end", ended.recv()).await.unwrap();
    assert!(said.ends_with(b"bye"), "{said:?}");
    run.taken(0).await;
    assert_eq!(run.said(), [""; 0]);
}

/// Two ends of a connection whose first sends into little room and whose
/// second takes little at a time.
async fn narrow() -> (TcpStream, TcpStream) {
    let listener = TcpSocket::new_v4().unwrap();
    listener.set_send_buffer_size(4096).unwrap();
    listener.bind((BRIDGE, 0).into()).unwrap();
    let listener = listener.listen(1).unwrap();
    let caller = TcpSocket::new_v4().unwrap();
    caller.set_recv_buffer_size(4096).unwrap();
    let caller = caller.connect(listener.local_addr().unwrap()).await;
    (listener.accept().await.unwrap().0, caller.unwrap())
}

#[tokio::test]
async fn what_a_factory_said_before_it_closed_still_arrives() {
    for late_words in [3, 0] {
        a_reset_after_an_answer(late_words).await;
    }
}

async fn a_reset_after_an_answer(late_words: usize) {
    let (here, mut caller) = narrow().await;
    let listener = TcpListener::bind((WEB, 0)).await.unwrap();
    let there = TcpStream::connect(listener.local_addr().unwrap());
    let there = there.await.unwrap();
    let (mut factory, _) = listener.accept().await.unwrap();
    let answer = pattern(48 << 10);
    factory.write_all(&answer).await.unwrap();
    let limits = unhurried();
    let carried = tokio::spawn(async move { carry(here, there, b"hello", &limits).await });
    // Closed with the hello unread, which resets the connection.
    soon("the hello", factory.readable()).await.unwrap();
    sleep(Duration::from_millis(200)).await;
    drop(factory);
    // They find the factory gone while most of the answer is still to pass.
    for _ in 0..late_words {
        caller.write_all(b"more").await.unwrap();
        sleep(Duration::from_millis(50)).await;
    }
    let got = rest(&mut caller).await;
    assert!(got == answer, "{} bytes of {}", got.len(), answer.len());
    // The caller has its time to end its own side.
    sleep(Duration::from_millis(100)).await;
    assert!(!carried.is_finished(), "closed under the caller");
    drop(caller);
    assert!(soon("the copy", carried).await.unwrap().is_ok());
}

/// A copy with `limits` to a factory that says `answer`, ends its side and
/// waits. The caller has ended its own, and its kernel takes little.
async fn answered(answer: &[u8], limits: Limits) -> (JoinHandle<bool>, TcpStream, TcpStream) {
    let (here, mut caller) = narrow().await;
    let listener = TcpListener::bind((WEB, 0)).await.unwrap();
    let there = TcpStream::connect(listener.local_addr().unwrap());
    let there = there.await.unwrap();
    let (mut factory, _) = listener.accept().await.unwrap();
    // Room for all of the answer in our kernel.
    let room = here.as_fd().try_clone_to_owned().unwrap();
    let room = TcpSocket::from_std_stream(room.into());
    room.set_send_buffer_size(KERNEL_BUFFER).unwrap();
    caller.shutdown().await.unwrap();
    factory.write_all(answer).await.unwrap();
    factory.shutdown().await.unwrap();
    let carried = tokio::spawn(async move { carry(here, there, b"hello", &limits).await.is_ok() });
    (carried, caller, factory)
}

#[tokio::test]
async fn a_place_is_held_until_the_caller_has_the_last_byte() {
    let answer = pattern(40 << 10);
    let (carried, mut caller, factory) = answered(&answer, unhurried()).await;
    // The factory is done, and the rest waits in the kernel.
    drop(factory);
    sleep(Duration::from_millis(300)).await;
    assert!(
        !carried.is_finished(),
        "not counted while bytes still leave"
    );
    let mut got = Vec::new();
    let end = soon("the answer", caller.read_to_end(&mut got)).await;
    assert!(end.is_ok() && got == answer, "{end:?}");
    assert!(soon("the copy", carried).await.unwrap());
}

#[tokio::test]
async fn nothing_waits_in_the_kernel_for_a_caller_that_takes_nothing() {
    let limits = Limits {
        last: Duration::from_millis(300),
        ..unhurried()
    };
    let answer = pattern(40 << 10);
    let (carried, mut caller, _factory) = answered(&answer, limits).await;
    assert!(soon("the copy", carried).await.unwrap());
    let mut got = Vec::new();
    let end = soon("the reset", caller.read_to_end(&mut got)).await;
    assert_eq!(end.unwrap_err().kind(), ErrorKind::ConnectionReset);
    assert!(got.len() < answer.len(), "all of it was kept");
}

#[tokio::test]
async fn a_caller_that_went_gives_its_place_back_at_once() {
    let silent = Factory::silent(WEB).await;
    // After its own end, when nobody reads it any more.
    let (run, mut caller) = begun(unhurried(), &silent).await;
    caller.shutdown().await.unwrap();
    sleep(Duration::from_millis(100)).await;
    assert_eq!(run.forwarder.places.open(), 1, "it may still read");
    caller.set_zero_linger().unwrap();
    drop(caller);
    run.taken(0).await;
    // While the factory takes nothing of what it sent.
    let (run, mut caller) = begun(unhurried(), &silent).await;
    let flood = async { while caller.write_all(&[7; 4096]).await.is_ok() {} };
    let _ = timeout(Duration::from_millis(500), flood).await;
    caller.set_zero_linger().unwrap();
    drop(caller);
    run.taken(0).await;
    // With a plain close, the first word for it tells.
    let (say, said) = tokio::sync::watch::channel(false);
    let later = Factory::start(WEB, move |mut stream| {
        let mut said = said.clone();
        async move {
            said.wait_for(|said| *said).await.unwrap();
            stream.write_all(b"answer").await.unwrap();
            std::future::pending::<()>().await;
        }
    })
    .await;
    let (run, caller) = begun(unhurried(), &later).await;
    drop(caller);
    sleep(Duration::from_millis(100)).await;
    say.send(true).unwrap();
    run.taken(0).await;
}

#[tokio::test]
async fn a_slow_reader_is_not_a_quiet_one() {
    let (here, mut caller) = narrow().await;
    let listener = TcpListener::bind((WEB, 0)).await.unwrap();
    let there = TcpStream::connect(listener.local_addr().unwrap());
    let there = there.await.unwrap();
    let (mut factory, _) = listener.accept().await.unwrap();
    let answer = pattern(32 << 10);
    factory.write_all(&answer).await.unwrap();
    // Less than it takes to pass on what one read of the factory gives.
    let limits = Limits {
        quiet: Duration::from_millis(700),
        ..unhurried()
    };
    let carried = tokio::spawn(async move { carry(here, there, b"hello", &limits).await });
    let mut got = Vec::new();
    while got.len() < answer.len() {
        let mut part = [0; 1024];
        let n = soon("a part", caller.read(&mut part)).await.unwrap();
        assert!(n > 0, "cut after {} bytes", got.len());
        got.extend_from_slice(&part[..n]);
        sleep(Duration::from_millis(100)).await;
    }
    assert!(got == answer, "not the whole answer");
    drop((caller, factory));
    let _ = soon("the copy", carried).await.unwrap();
}

#[tokio::test]
async fn a_changed_list_counts_from_the_next_connection() {
    let (web, api) = (Factory::echo(WEB).await, Factory::echo(API).await);
    let run = Run::start(unhurried(), "").await;
    let hello = rustls_hello(WEB_NAME);
    nothing_for(&run, &hello).await;
    run.says(Refused::Unknown).await;
    for (factory, other) in [(&web, &api), (&api, &web)] {
        run.list(factory.line(WEB_NAME));
        let before = other.taken();
        let mut caller = run.workshop().await;
        caller.write_all(&hello).await.unwrap();
        caller.shutdown().await.unwrap();
        assert_eq!(rest(&mut caller).await, hello);
        assert_eq!(other.taken(), before);
    }
    run.list("");
    let taken = (web.taken(), api.taken());
    nothing_for(&run, &hello).await;
    std::fs::remove_file(run.dir.path().join("factories")).unwrap();
    nothing_for(&run, &hello).await;
    run.says(Refused::NoList).await;
    // A list too long to be one is none, whatever its first line says.
    run.list(web.line(WEB_NAME) + &api.line(API_NAME).repeat(4000));
    nothing_for(&run, &hello).await;
    assert_eq!((web.taken(), api.taken()), taken);
}

#[test]
fn a_damaged_line_shuts_its_own_factory_alone() {
    let dir = TestDir::new("read-forward-list");
    let setup = Setup {
        listen: "10.88.0.1:8483".parse().unwrap(),
        workshop: "10.88.0.9".parse().unwrap(),
        factories: dir.path().join("factories"),
    };
    let find = |list: &[u8], name: &str| {
        std::fs::write(&setup.factories, list).unwrap();
        list::find(&setup, name)
    };
    let good = "acme-api.incus 10.88.0.12:8083\n";
    let api = Ok("10.88.0.12:8083".parse().unwrap());
    let web = "acme-web.incus 10.88.0.11:8083\n";
    let both = web.to_owned() + good;
    let first = Ok("10.88.0.11:8083".parse().unwrap());
    assert_eq!(find(both.as_bytes(), WEB_NAME), first);
    for damaged in [
        &b"acme-web.incus\n"[..],
        b"acme-web.incus \n",
        b"acme-web.incus  10.88.0.11:8083\n",
        b"acme-web.incus\t10.88.0.11:8083\n",
        b" acme-web.incus 10.88.0.11:8083\n",
        b"acme-web.incus 10.88.0.11:8083 \n",
        b"acme-web.incus 10.88.0.11:8083\r\n",
        b"acme-web.incus 10.88.0.11:8083 more\n",
        b"acme-web.incus 10.88.0.11\n",
        b"acme-web.incus 10.88.0.11:0\n",
        b"acme-web.incus 10.88.0.11:80830\n",
        b"acme-web.incus 10.88.0.11:80\xff83\n",
        b"acme-web.incus other.example:8083\n",
        b"acme-web.incus [::1]:8083\n",
        // The host's own, the workshop's, the bridge's two ends, elsewhere.
        b"acme-web.incus 10.88.0.1:8083\n",
        b"acme-web.incus 10.88.0.9:8083\n",
        b"acme-web.incus 10.88.0.0:8083\n",
        b"acme-web.incus 10.88.0.255:8083\n",
        b"acme-web.incus 10.88.1.11:8083\n",
        b"acme-web.incus 127.0.0.1:8083\n",
        b"acme-web.incus 169.254.169.254:80\n",
        b"ACME-web.incus 10.88.0.11:8083\n",
    ] {
        let shown = String::from_utf8_lossy(damaged);
        let list = [damaged, good.as_bytes()].concat();
        assert_eq!(find(&list, WEB_NAME), Err(Refused::Damaged(1)), "{shown:?}");
        assert_eq!(find(&list, API_NAME), api, "{shown:?}");
    }
    let twice = both.clone() + "acme-web.incus 10.88.0.13:8083\n";
    assert_eq!(find(twice.as_bytes(), WEB_NAME), Err(Refused::Damaged(3)));
    assert_eq!(find(twice.as_bytes(), API_NAME), api);
    // Cut in its last line: `:808` is a port too.
    let cut = format!("{good}{}", &web[..web.len() - 2]);
    assert_eq!(find(cut.as_bytes(), WEB_NAME), Err(Refused::Damaged(2)));
    assert_eq!(find(b"", WEB_NAME), Err(Refused::Unknown));
}

#[tokio::test]
async fn a_factory_that_is_not_there_is_said_by_the_lists_address() {
    let gone = Factory::echo(WEB).await;
    let (line, at) = (gone.line(WEB_NAME), gone.at);
    gone.serving.abort();
    until("the port is shut", || {
        std::net::TcpStream::connect(at).is_err()
    })
    .await;
    let run = Run::start(unhurried(), &line).await;
    nothing_for(&run, &rustls_hello(WEB_NAME)).await;
    let SocketAddr::V4(at) = at else {
        panic!("an address of the loopback");
    };
    run.says(Refused::NotReached(at)).await;
    run.taken(0).await;
}

#[tokio::test]
async fn each_kind_of_refusal_has_one_line_in_its_time() {
    let run = Run::start(unhurried(), "").await;
    for _ in 0..20 {
        nothing_for(&run, &rustls_hello("other.incus")).await;
        nothing_for(&run, &hello_with(&[])).await;
    }
    run.says(Refused::Unknown).await;
    run.says(Refused::NoName).await;
    assert_eq!(run.said().len(), 2, "{:?}", run.said());
}

#[tokio::test]
async fn the_log_tells_factories_apart_and_keeps_no_more_than_so_many() {
    let run = Run::start(unhurried(), "").await;
    let at = |n: u32| SocketAddrV4::new(Ipv4Addr::from(0x0a58_0000 + n), 8083);
    for _ in 0..3 {
        run.forwarder.refused(Refused::Full(at(1)));
        run.forwarder.refused(Refused::Full(at(2)));
        run.forwarder.refused(Refused::NotReached(at(2)));
    }
    let line = |why| format!("{NAME}: {why} (1 since the last line of this)");
    assert_eq!(
        run.said(),
        [
            line(Refused::Full(at(1))),
            line(Refused::Full(at(2))),
            line(Refused::NotReached(at(2)))
        ]
    );
    for n in 0..2000 {
        run.forwarder.refused(Refused::Late(at(n)));
    }
    assert!(run.said().len() <= SAID_APART + 1, "{}", run.said().len());
    assert!(run.forwarder.said.lock().unwrap().len() <= SAID_APART + 1);
}

/// The numbers of the factory's read server for the one address that all of
/// this comes from: its places for an address with a good key, and those for
/// connections with one.
#[test]
fn the_places_for_a_factory_stay_under_its_own() {
    const KEPT_FOR_A_KNOWN_ADDRESS: usize = 16;
    const WITH_A_KEY: usize = 32;
    const FACTORYS_TIME_FOR_A_KEY: Duration = Duration::from_secs(5);
    const { assert!(LIMITS.each < KEPT_FOR_A_KNOWN_ADDRESS && LIMITS.each < WITH_A_KEY) };
    const { assert!(LIMITS.each * 2 <= LIMITS.all) };
    assert!(LIMITS.hello < FACTORYS_TIME_FOR_A_KEY);
    let unit = include_str!("../../../../deploy/system/industry-read-forward.service");
    let has = |key: &str| {
        let line = unit.lines().find_map(|line| line.strip_prefix(key));
        line.expect("the unit names it")
    };
    let descriptors: usize = has("LimitNOFILE=").parse().unwrap();
    assert!(descriptors >= 2 * LIMITS.all + 2 * LIMITS.unnamed + 64);
    // What the kernel may hold for one socket: twice what is asked for each
    // direction, and past that the one part it was filling, 64 KiB sent and,
    // with its bookkeeping, 128 KiB received.
    let asked = 2 * KERNEL_BUFFER as usize;
    let socket = (asked + (64 << 10)) + (asked + (128 << 10));
    let copies = 2 * BUFFER;
    let unnamed = LIMITS.unnamed * (socket + hello::MOST);
    let worst = LIMITS.all * (2 * socket + copies) + unnamed;
    let memory = has("MemoryMax=").strip_suffix('M').unwrap();
    let memory = memory.parse::<usize>().unwrap() << 20;
    // The program's own, and what the kernel keeps in hand for each processor.
    assert!(memory >= worst + (64 << 20), "{worst} of {memory}");
}

/// The client's times for an ordinary answer and for a part of a log, with
/// its wait for the end, and the factory's for the largest part: 5 s for the
/// key, 3 for its place and 58 to send it.
#[test]
fn no_time_here_cuts_what_the_client_and_the_factory_allow() {
    const { assert!(QUIET.as_secs() > 20 && QUIET.as_secs() < LIMITS.total.as_secs()) };
    const { assert!(LIMITS.total.as_secs() > 70 + 1) };
    const { assert!(LIMITS.total.as_secs() > 5 + 3 + 58 + LIMITS.last.as_secs()) };
    // The last of an answer, at the least that the factory lets a reader take.
    let slowest = 128 * 1024 / 11;
    assert!(LIMITS.last.as_secs() * slowest >= u64::from(2 * KERNEL_BUFFER));
}

/// What the kernel may hold for `stream`, sent and received.
fn kernel_buffers(stream: &impl AsFd) -> [u32; 2] {
    let same = stream.as_fd().try_clone_to_owned().unwrap();
    let socket = TcpSocket::from_std_stream(same.into());
    [
        socket.send_buffer_size().unwrap(),
        socket.recv_buffer_size().unwrap(),
    ]
}

#[tokio::test]
async fn every_socket_of_a_connection_has_its_bound_in_the_kernel() {
    let listener = listen(SocketAddrV4::new(BRIDGE, 0)).unwrap();
    let SocketAddr::V4(at) = listener.local_addr().unwrap() else {
        panic!("an address of the loopback");
    };
    let mut ours = connect(at).await.unwrap();
    let (mut taken, _) = listener.accept().await.unwrap();
    // The kernel lets a buffer grow as it is read, where it is not asked for.
    let sent = pattern(8 << 20);
    for turn in 0..2 {
        let (from, to) = match turn {
            0 => (&mut ours, &mut taken),
            _ => (&mut taken, &mut ours),
        };
        let mut got = vec![0; sent.len()];
        let (sent, got) = tokio::join!(from.write_all(&sent), to.read_exact(&mut got));
        assert!(sent.is_ok() && got.is_ok());
    }
    for stream in [&ours, &taken] {
        assert_eq!(kernel_buffers(stream), [2 * KERNEL_BUFFER; 2]);
    }
}

#[test]
fn the_words_of_the_start_name_a_bridge_a_workshop_on_it_and_a_list() {
    let of = |words: &str| Setup::of(words.split(' ').map(str::to_owned));
    let good = "--listen 10.88.0.1:8483 --workshop 10.88.0.9 --factories /x";
    let setup = of(good).unwrap();
    assert_eq!(setup.listen, "10.88.0.1:8483".parse().unwrap());
    assert_eq!(setup.workshop, "10.88.0.9".parse::<Ipv4Addr>().unwrap());
    assert_eq!(setup.factories, Path::new("/x"));
    for (from, to, why) in [
        ("10.88.0.9", "10.88.1.9", "--workshop"),
        ("10.88.0.9", "10.88.0.1", "--workshop"),
        ("10.88.0.9", "workshop.incus", "--workshop"),
        ("10.88.0.1:8483", "[::1]:8483", "--listen"),
        ("10.88.0.1:8483", "10.88.0.1", "--listen"),
        (" --factories /x", "", "--factories"),
        (" /x", "", "no value"),
        ("--factories", "--factory", "not known"),
        ("/x", "/x --factories /y", "twice"),
    ] {
        let words = good.replace(from, to);
        let said = of(&words).expect_err(&words);
        assert!(said.contains(why), "{words}: {said}");
    }
}

/// A read that ends by a reset is an end too: `rest` hides which, so the end
/// of a refused stranger is looked at here.
#[tokio::test]
async fn a_stranger_is_closed_before_it_says_anything() {
    let run = Run::start(unhurried(), "").await;
    let mut caller = run.from(STRANGER).await;
    let got = soon("the close", caller.read(&mut [0; 8])).await;
    assert!(matches!(got, Ok(0)) || got.is_err_and(|e| e.kind() == ErrorKind::ConnectionReset));
}
